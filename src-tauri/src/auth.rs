use crate::store::{self, Account, MsaTokenRecord};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MS_CLIENT_ID: &str = "00000000441cc96b";
const MS_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCodePrompt {
    pub user_code: String,
    pub device_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeApiResponse {
    user_code: String,
    device_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct MsTokenResponse {
    access_token: String,
    refresh_token: String,
}

#[derive(Debug, Deserialize)]
struct MsTokenErrorResponse {
    error: String,
    #[serde(default)]
    error_description: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxAuthResponse {
    token: String,
    display_claims: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct McAuthResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Debug, Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn format_uuid(raw: &str) -> Result<String, String> {
    let hex: String = raw.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid Minecraft UUID returned by Mojang".into());
    }
    let lower = hex.to_ascii_lowercase();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &lower[0..8],
        &lower[8..12],
        &lower[12..16],
        &lower[16..20],
        &lower[20..32]
    ))
}

fn auth_http() -> reqwest::Client {
    reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("RimeLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn validate_ms_verification_uri(raw: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(raw.trim())
        .map_err(|_| "Invalid Microsoft verification URL".to_string())?;
    if url.scheme() != "https" {
        return Err("Verification URL must use HTTPS".into());
    }
    let host = url.host_str().unwrap_or("");
    if !matches!(host, "www.microsoft.com" | "microsoft.com" | "login.live.com") {
        return Err("Untrusted Microsoft verification host".into());
    }
    Ok(url.to_string())
}

fn xsts_error_message(xerr: u64) -> String {
    match xerr {
        2148916233 => "This Microsoft account does not have an Xbox profile yet. Sign in at xbox.com once to create it.".into(),
        2148916235 => "Xbox Live is unavailable in this account's region.".into(),
        2148916236 | 2148916237 => "Xbox Live requires adult verification on this Microsoft account.".into(),
        2148916238 => "Child accounts must be added to a Microsoft Family before playing Minecraft.".into(),
        code => format!("Xbox Live authorization failed (error {code})."),
    }
}

pub fn validate_player_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 16 {
        return Err("Player name must be 1-16 characters".into());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("Player name may only contain letters, numbers, and underscores (_)".into());
    }
    Ok(trimmed.to_string())
}

pub fn offline_uuid(name: &str) -> String {
    let mut h = Md5::new();
    h.update(format!("OfflinePlayer:{name}").as_bytes());
    let mut b = h.finalize();
    b[6] = (b[6] & 0x0f) | 0x30;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn offline_account(name: &str) -> Account {
    let uuid = offline_uuid(name);
    Account {
        id: uuid.clone(),
        name: name.to_string(),
        uuid,
        kind: "offline".into(),
    }
}

pub fn save_account(acc: &Account) {
    let mut accs = store::load_accounts();
    accs.retain(|a| a.id != acc.id);
    accs.push(acc.clone());
    store::save_accounts(&accs);
    let id = acc.id.clone();
    store::Settings::update(|s| {
        s.active_account = Some(id);
    });
}

pub async fn begin_ms_device_flow() -> Result<DeviceCodePrompt, String> {
    let client = auth_http();
    let res = client
        .post("https://login.live.com/oauth20_connect.srf")
        .form(&[
            ("scope", MS_SCOPE),
            ("client_id", MS_CLIENT_ID),
            ("response_type", "device_code"),
        ])
        .send()
        .await
        .map_err(|e| format!("Could not reach Microsoft login: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("Microsoft login returned status {}", res.status()));
    }

    let parsed: DeviceCodeApiResponse = res
        .json()
        .await
        .map_err(|e| format!("Invalid Microsoft device code response: {e}"))?;
    let verification_uri = validate_ms_verification_uri(&parsed.verification_uri)?;

    Ok(DeviceCodePrompt {
        user_code: parsed.user_code,
        device_code: parsed.device_code,
        verification_uri,
        expires_in: parsed.expires_in.max(60),
        interval: parsed.interval.clamp(2, 15),
    })
}

async fn exchange_ms_to_minecraft(
    client: &reqwest::Client,
    ms_access_token: &str,
) -> Result<(String, String, u64), String> {
    let xbl_res = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": ms_access_token
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await
        .map_err(|e| format!("Xbox Live request failed: {e}"))?;

    if !xbl_res.status().is_success() {
        return Err(format!("Xbox Live login failed ({})", xbl_res.status()));
    }

    let xbl: XboxAuthResponse = xbl_res
        .json()
        .await
        .map_err(|e| format!("Invalid Xbox Live response: {e}"))?;
    let uhs = xbl
        .display_claims
        .get("xui")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|o| o.get("uhs"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing Xbox user hash (uhs)".to_string())?
        .to_string();

    let xsts_res = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl.token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await
        .map_err(|e| format!("XSTS request failed: {e}"))?;

    if !xsts_res.status().is_success() {
        let status = xsts_res.status();
        let body: serde_json::Value = xsts_res.json().await.unwrap_or_default();
        if let Some(xerr) = body.get("XErr").and_then(|v| v.as_u64()) {
            return Err(xsts_error_message(xerr));
        }
        return Err(format!("XSTS authorization failed ({status})"));
    }

    let xsts: XboxAuthResponse = xsts_res
        .json()
        .await
        .map_err(|e| format!("Invalid XSTS response: {e}"))?;
    let xuid = xsts
        .display_claims
        .get("xui")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|o| o.get("xid"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mc_res = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({
            "identityToken": format!("XBL3.0 x={uhs};{}", xsts.token)
        }))
        .send()
        .await
        .map_err(|e| format!("Minecraft services login failed: {e}"))?;

    if !mc_res.status().is_success() {
        return Err(format!("Minecraft authentication failed ({})", mc_res.status()));
    }

    let mc: McAuthResponse = mc_res
        .json()
        .await
        .map_err(|e| format!("Invalid Minecraft auth response: {e}"))?;
    let expires_at = now_epoch_secs().saturating_add(mc.expires_in);
    Ok((mc.access_token, xuid, expires_at))
}

async fn fetch_mc_profile(
    client: &reqwest::Client,
    mc_access_token: &str,
) -> Result<(String, String), String> {
    let res = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .header("Authorization", format!("Bearer {mc_access_token}"))
        .send()
        .await
        .map_err(|e| format!("Could not load Minecraft profile: {e}"))?;

    if res.status().as_u16() == 404 {
        return Err("This Microsoft account does not own Minecraft Java Edition.".into());
    }
    if !res.status().is_success() {
        return Err(format!("Minecraft profile request failed ({})", res.status()));
    }

    let prof: McProfileResponse = res
        .json()
        .await
        .map_err(|e| format!("Invalid Minecraft profile response: {e}"))?;
    let uuid = format_uuid(&prof.id)?;
    let name = validate_player_name(&prof.name)?;
    Ok((uuid, name))
}

pub async fn poll_ms_device_flow(
    device_code: &str,
    interval_secs: u64,
    expires_in_secs: u64,
    cancel_flag: &AtomicBool,
) -> Result<Account, String> {
    let client = auth_http();
    let deadline = Instant::now() + Duration::from_secs(expires_in_secs.clamp(60, 1200));
    let mut step = Duration::from_secs(interval_secs.clamp(2, 15));

    let ms_tokens = loop {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Sign-in was cancelled.".into());
        }
        if Instant::now() >= deadline {
            return Err("The Microsoft sign-in code expired. Please try again.".into());
        }

        tokio::time::sleep(step).await;
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Sign-in was cancelled.".into());
        }

        let token_url = format!("https://login.live.com/oauth20_token.srf?client_id={MS_CLIENT_ID}");
        let res = client
            .post(&token_url)
            .form(&[
                ("client_id", MS_CLIENT_ID),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await
            .map_err(|e| format!("Microsoft sign-in polling failed: {e}"))?;

        let status = res.status();
        let body = res
            .text()
            .await
            .map_err(|e| format!("Could not read Microsoft response: {e}"))?;

        if status.is_success() {
            if let Ok(ok) = serde_json::from_str::<MsTokenResponse>(&body) {
                break ok;
            }
        }

        if let Ok(err) = serde_json::from_str::<MsTokenErrorResponse>(&body) {
            match err.error.as_str() {
                "authorization_pending" => continue,
                "slow_down" => {
                    step = (step + Duration::from_secs(2)).min(Duration::from_secs(15));
                    continue;
                }
                "expired_token" => {
                    return Err("The Microsoft sign-in code expired. Please try again.".into());
                }
                "authorization_declined" => {
                    return Err("Sign-in was declined on Microsoft.".into());
                }
                _ => {
                    let detail = if err.error_description.is_empty() {
                        err.error
                    } else {
                        err.error_description
                    };
                    return Err(format!("Microsoft sign-in failed: {detail}"));
                }
            }
        }
    };

    let (mc_access_token, xuid, expires_at) =
        exchange_ms_to_minecraft(&client, &ms_tokens.access_token).await?;
    let (uuid, name) = fetch_mc_profile(&client, &mc_access_token).await?;

    store::save_msa_token(&MsaTokenRecord {
        account_id: uuid.clone(),
        refresh_token: ms_tokens.refresh_token,
        mc_access_token,
        xuid,
        expires_at,
    });

    let acc = Account {
        id: uuid.clone(),
        name,
        uuid,
        kind: "msa".into(),
    };
    save_account(&acc);
    Ok(acc)
}

pub async fn ensure_fresh_msa_token(account_id: &str) -> Result<(String, String), String> {
    let rec = store::load_msa_token(account_id)
        .ok_or_else(|| "Microsoft session expired. Please sign in again on the Accounts tab.".to_string())?;

    if rec.expires_at > now_epoch_secs().saturating_add(300) && !rec.mc_access_token.is_empty() {
        return Ok((rec.mc_access_token, rec.xuid));
    }

    let client = auth_http();
    let token_url = format!("https://login.live.com/oauth20_token.srf?client_id={MS_CLIENT_ID}");
    let res = client
        .post(&token_url)
        .form(&[
            ("client_id", MS_CLIENT_ID),
            ("refresh_token", rec.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
            ("scope", MS_SCOPE),
        ])
        .send()
        .await
        .map_err(|e| format!("Could not refresh Microsoft session: {e}"))?;

    if !res.status().is_success() {
        if matches!(res.status().as_u16(), 400 | 401) {
            store::remove_msa_token(account_id);
        }
        return Err("Microsoft session expired. Please sign in again on the Accounts tab.".into());
    }

    let ms_tokens: MsTokenResponse = res
        .json()
        .await
        .map_err(|_| "Microsoft session expired. Please sign in again on the Accounts tab.".to_string())?;

    let (mc_access_token, xuid, expires_at) =
        exchange_ms_to_minecraft(&client, &ms_tokens.access_token).await?;

    store::save_msa_token(&MsaTokenRecord {
        account_id: account_id.to_string(),
        refresh_token: ms_tokens.refresh_token,
        mc_access_token: mc_access_token.clone(),
        xuid: xuid.clone(),
        expires_at,
    });

    Ok((mc_access_token, xuid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_player_name_accepts_valid_and_rejects_injections() {
        assert_eq!(validate_player_name("snowy_tsuki").unwrap(), "snowy_tsuki");
        assert_eq!(validate_player_name("  Steve_123 ").unwrap(), "Steve_123");
        assert!(validate_player_name("").is_err());
        assert!(validate_player_name("toolongplayername1").is_err());
        assert!(validate_player_name("--accessToken").is_err());
        assert!(validate_player_name("../evil").is_err());
        assert!(validate_player_name("${auth_uuid}").is_err());
        assert!(validate_player_name("bad name").is_err());
    }

    #[test]
    fn format_uuid_normalizes_hyphenless_and_rejects_bad_input() {
        assert_eq!(
            format_uuid("069a79f444e94726a5befca90e38aaf5").unwrap(),
            "069a79f4-44e9-4726-a5be-fca90e38aaf5"
        );
        assert!(format_uuid("not-a-uuid").is_err());
    }

    #[test]
    fn xsts_error_message_handles_known_xbox_codes() {
        assert!(xsts_error_message(2148916233).contains("xbox.com"));
        assert!(xsts_error_message(2148916238).contains("Family"));
    }
}
