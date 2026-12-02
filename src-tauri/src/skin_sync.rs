//! Decentralized community Skin & Cape sync over BitTorrent Mainline DHT (BEP-44).
//!
//! Zero central server, zero inbound ports opened on user routers, zero direct
//! peer-to-peer IP exposure between players:
//! - Catalog/Mojang textures store only a verified HTTPS CDN URL + SHA-256.
//! - Custom local PNG textures (<= 28 KB, or a 64x64 DHT companion for huge HD PNGs)
//!   are split into <= 900-byte BEP-44 immutable chunks addressed by SHA-1 and
//!   verified against exact SHA-256 on reassembly.

use crate::auth;
use crate::mojang;
use crate::skins;
use crate::store;
use base64::Engine as _;
use ed25519_dalek::{
    Signature as OwnerSignature, Signer as _, SigningKey as OwnerSigningKey,
    VerifyingKey as OwnerVerifyingKey,
};
use mainline::{async_dht::AsyncDht, Dht, Id, MutableItem, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DHT_CHUNK_BYTES: usize = 900;
const MAX_DHT_CHUNKS: usize = 32;
const MAX_DHT_RAW_PNG_BYTES: usize = DHT_CHUNK_BYTES * MAX_DHT_CHUNKS;
const MAX_REMOTE_TEXTURE_BYTES: usize = 2 * 1024 * 1024;
const POSITIVE_CACHE_TTL: Duration = Duration::from_secs(600);
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(180);
const DHT_OP_TIMEOUT: Duration = Duration::from_secs(4);
const FUTURE_TS_TOLERANCE_SECS: u64 = 300;
const FUTURE_SEQ_TOLERANCE_MINS: i64 = 5;
const SALT_SKIN_V1: &[u8] = b"snowy-skin-v1";

fn cdn_http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!(
                "RimeLauncher/",
                env!("CARGO_PKG_VERSION"),
                " (rimelauncher.vercel.app)"
            ))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("cdn reqwest client")
    })
}

async fn fetch_cdn_bytes_strict(url: &str, max_bytes: usize) -> Option<Vec<u8>> {
    use futures_util::StreamExt as _;
    if !is_allowed_cdn_url(url) {
        return None;
    }
    let resp = cdn_http().get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length() {
        if len as usize > max_bytes {
            return None;
        }
    }
    let mut stream = resp.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        let c = chunk.ok()?;
        if out.len().saturating_add(c.len()) > max_bytes {
            return None;
        }
        out.extend_from_slice(&c);
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}

fn seen_seq_map() -> &'static Mutex<HashMap<String, i64>> {
    static M: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn accept_monotonic_seq(player_key: &str, seq: i64, max_sane_seq: i64) -> bool {
    if seq <= 0 || seq > max_sane_seq {
        return false;
    }
    if let Ok(mut map) = seen_seq_map().lock() {
        if let Some(&prev) = map.get(player_key) {
            if seq < prev {
                return false;
            }
        }
        if map.len() > 2048 {
            // Evict the oldest/lowest-seq half while preserving recent anti-rollback entries.
            let mut entries: Vec<(String, i64)> = map.iter().map(|(k, &v)| (k.clone(), v)).collect();
            entries.sort_by_key(|(_, v)| *v);
            for (k, _) in entries.into_iter().take(1024) {
                if k != player_key {
                    map.remove(&k);
                }
            }
        }
        map.insert(player_key.to_string(), seq);
    }
    true
}

static OWNER_KEY_LOCK: Mutex<()> = Mutex::new(());
static TOFU_LOCK: Mutex<()> = Mutex::new(());

fn local_owner_key() -> Option<OwnerSigningKey> {
    let _g = OWNER_KEY_LOCK.lock().ok()?;
    let path = store::root().join("identity.key");
    if let Ok(bytes) = store::read_file_bounded(&path, 64) {
        if bytes.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            return Some(OwnerSigningKey::from_bytes(&arr));
        }
    }
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).ok()?;
    let _ = store::write_bytes_atomic_private(&path, &seed);
    Some(OwnerSigningKey::from_bytes(&seed))
}

fn owner_sign_message(rec: &CommunitySkinRecord) -> Vec<u8> {
    format!(
        "snowy-owner-v1:{}:{}:{}:{}:{}:{}",
        rec.name.to_ascii_lowercase(),
        rec.ts,
        rec.model,
        rec.skin_sha256.as_deref().unwrap_or(""),
        rec.cape_sha256.as_deref().unwrap_or(""),
        rec.skin_cdn.as_deref().unwrap_or("")
    )
    .into_bytes()
}

fn sign_record_with_key(rec: &mut CommunitySkinRecord, key: &OwnerSigningKey) {
    let msg = owner_sign_message(rec);
    let sig = key.sign(&msg);
    rec.owner_pk = Some(base64::engine::general_purpose::STANDARD.encode(key.verifying_key().to_bytes()));
    rec.owner_sig = Some(base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()));
}

fn verify_record_owner_sig(rec: &CommunitySkinRecord) -> Option<String> {
    let pk_b64 = rec.owner_pk.as_deref()?;
    let sig_b64 = rec.owner_sig.as_deref()?;
    let pk_raw = base64::engine::general_purpose::STANDARD.decode(pk_b64).ok()?;
    let sig_raw = base64::engine::general_purpose::STANDARD.decode(sig_b64).ok()?;
    if pk_raw.len() != 32 || sig_raw.len() != 64 {
        return None;
    }
    let mut pk_arr = [0u8; 32];
    pk_arr.copy_from_slice(&pk_raw);
    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(&sig_raw);
    let vk = OwnerVerifyingKey::from_bytes(&pk_arr).ok()?;
    let sig = OwnerSignature::from_bytes(&sig_arr);
    let msg = owner_sign_message(rec);
    vk.verify_strict(&msg, &sig).ok()?;
    Some(pk_b64.to_string())
}

fn tofu_path() -> PathBuf {
    cache_dir().join("skin-tofu.json")
}

/// Trust-On-First-Use (TOFU) pin verification:
/// - If a username already has a pinned Ed25519 owner key, reject any update
///   not validly signed by that exact owner key.
/// - If a username is unpinned and the record carries a valid signature, pin it.
/// - Unsigned legacy records are allowed only when no owner key is pinned yet.
fn verify_and_pin_tofu(
    pins: &mut BTreeMap<String, String>,
    player_key: &str,
    rec: &CommunitySkinRecord,
) -> (bool, bool) {
    let verified_pk = verify_record_owner_sig(rec);
    if rec.owner_pk.is_some() && verified_pk.is_none() {
        return (false, false);
    }
    if let Some(pinned) = pins.get(player_key) {
        return (verified_pk.as_deref() == Some(pinned.as_str()), false);
    }
    if let Some(pk) = verified_pk {
        if pins.len() > 4096 {
            if let Some(first_k) = pins.keys().next().cloned() {
                pins.remove(&first_k);
            }
        }
        pins.insert(player_key.to_string(), pk);
        return (true, true);
    }
    (true, false)
}

fn check_tofu_store(player_key: &str, rec: &CommunitySkinRecord) -> bool {
    let _g = TOFU_LOCK.lock().ok();
    let path = tofu_path();
    let mut pins: BTreeMap<String, String> = store::read_json(&path).unwrap_or_default();
    let (ok, changed) = verify_and_pin_tofu(&mut pins, player_key, rec);
    if ok && changed {
        let _ = store::write_json(&path, &pins);
    }
    ok
}

fn is_player_blocked(clean_name: &str) -> bool {
    let lower = clean_name.to_ascii_lowercase();
    store::Settings::load()
        .skin_sync_blocked
        .iter()
        .any(|b| b.trim().eq_ignore_ascii_case(&lower))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CommunitySkinRecord {
    pub v: u8,
    pub name: String,
    pub ts: u64,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_cdn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_idx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_cdn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_idx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_pk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_sig: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedCommunitySkin {
    pub model: String,
    pub skin_bytes: Option<Vec<u8>>,
    pub cape_bytes: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct DiskCacheMeta {
    cached_at_secs: u64,
    model: String,
    skin_sha256: Option<String>,
    cape_sha256: Option<String>,
}

enum CacheEntry {
    Hit {
        at: Instant,
        data: ResolvedCommunitySkin,
    },
    Miss {
        at: Instant,
    },
}

static DHT_NODE: OnceLock<Result<AsyncDht, String>> = OnceLock::new();
static RESOLVE_CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();

fn cache_map() -> &'static Mutex<HashMap<String, CacheEntry>> {
    RESOLVE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_dir() -> PathBuf {
    store::root().join("cache").join("community-skins")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

pub fn signing_key_for_player(clean_name: &str) -> SigningKey {
    let mut h = Sha256::new();
    h.update(b"snowy-skin-dir-v1:");
    h.update(clean_name.to_ascii_lowercase().as_bytes());
    let digest = h.finalize();
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&digest[..32]);
    SigningKey::from_bytes(&seed)
}

pub fn is_allowed_cdn_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.len() > 256 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = if let Some(r) = trimmed.strip_prefix("https://texture.laby.net/") {
        r
    } else if let Some(r) = trimmed.strip_prefix("https://textures.minecraft.net/texture/") {
        r
    } else {
        return false;
    };
    !rest.is_empty()
        && !rest.contains("..")
        && !rest.contains('?')
        && !rest.contains('#')
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

pub fn split_for_dht(bytes: &[u8]) -> Result<Vec<&[u8]>, String> {
    if bytes.is_empty() || bytes.len() > MAX_DHT_RAW_PNG_BYTES {
        return Err("Payload exceeds BEP-44 chunk budget".into());
    }
    Ok(bytes.chunks(DHT_CHUNK_BYTES).collect())
}

pub fn prepare_dht_skin_bytes(original: &[u8]) -> Option<Vec<u8>> {
    if original.len() <= MAX_DHT_RAW_PNG_BYTES {
        return Some(original.to_vec());
    }
    // Huge HD skin (> 28 KB): create a crisp 64x64 companion PNG for DHT peers
    // while the local player keeps rendering the full HD PNG on their own PC.
    let (w, h, rgba) = skins::decode_png_rgba_pub(original)?;
    let (dst_w, dst_h) = if w == h { (64u32, 64u32) } else { (64u32, 32u32) };
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..dst_h as usize {
        let sy = ((y as u64) * (h as u64) / (dst_h as u64)).min((h - 1) as u64) as usize;
        for x in 0..dst_w as usize {
            let sx = ((x as u64) * (w as u64) / (dst_w as u64)).min((w - 1) as u64) as usize;
            let si = (sy * (w as usize) + sx) * 4;
            let di = (y * (dst_w as usize) + x) * 4;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    let encoded = skins::encode_png_rgba_pub(dst_w, dst_h, &out).ok()?;
    if encoded.len() <= MAX_DHT_RAW_PNG_BYTES {
        Some(encoded)
    } else {
        None
    }
}

pub fn prepare_dht_cape_bytes(original: &[u8]) -> Option<Vec<u8>> {
    if original.len() <= MAX_DHT_RAW_PNG_BYTES {
        return Some(original.to_vec());
    }
    let (w, h, rgba) = skins::decode_png_rgba_pub(original)?;
    let (dst_w, dst_h) = (64u32, 32u32);
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..dst_h as usize {
        let sy = ((y as u64) * (h as u64) / (dst_h as u64)).min((h - 1) as u64) as usize;
        for x in 0..dst_w as usize {
            let sx = ((x as u64) * (w as u64) / (dst_w as u64)).min((w - 1) as u64) as usize;
            let si = (sy * (w as usize) + sx) * 4;
            let di = (y * (dst_w as usize) + x) * 4;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    let encoded = skins::encode_png_rgba_pub(dst_w, dst_h, &out).ok()?;
    if encoded.len() <= MAX_DHT_RAW_PNG_BYTES {
        Some(encoded)
    } else {
        None
    }
}

fn ensure_dht() -> Result<&'static AsyncDht, String> {
    let res = DHT_NODE.get_or_init(|| {
        Dht::client()
            .map(|d| d.as_async())
            .map_err(|e| format!("Failed to start Mainline DHT client: {e}"))
    });
    res.as_ref().map_err(|e| e.clone())
}

async fn put_indexed_chunks_with_dht(dht: &AsyncDht, png: &[u8]) -> Result<String, String> {
    let chunks = split_for_dht(png)?;
    let futs = chunks.into_iter().map(|chunk| async move {
        tokio::time::timeout(DHT_OP_TIMEOUT, dht.put_immutable(chunk))
            .await
            .map_err(|_| "DHT immutable chunk upload timed out".to_string())?
            .map_err(|e| format!("DHT chunk upload failed: {e}"))
    });
    let results = futures_util::future::join_all(futs).await;
    let mut index_bytes = Vec::with_capacity(results.len() * 20);
    for r in results {
        let id = r?;
        index_bytes.extend_from_slice(id.as_bytes());
    }
    let idx_id = tokio::time::timeout(DHT_OP_TIMEOUT, dht.put_immutable(&index_bytes))
        .await
        .map_err(|_| "DHT chunk index upload timed out".to_string())?
        .map_err(|e| format!("DHT chunk index upload failed: {e}"))?;
    Ok(hex::encode(idx_id.as_bytes()))
}

async fn fetch_indexed_chunks_with_dht(
    dht: &AsyncDht,
    idx_hex: &str,
    expected_sha256: &str,
) -> Option<Vec<u8>> {
    let raw_idx = hex::decode(idx_hex).ok()?;
    if raw_idx.len() != 20 {
        return None;
    }
    let mut idx_arr = [0u8; 20];
    idx_arr.copy_from_slice(&raw_idx);
    let idx_id = Id::from_bytes(idx_arr).ok()?;
    let index_bytes = tokio::time::timeout(DHT_OP_TIMEOUT, dht.get_immutable(idx_id))
        .await
        .ok()??;
    if index_bytes.is_empty()
        || index_bytes.len() % 20 != 0
        || index_bytes.len() / 20 > MAX_DHT_CHUNKS
    {
        return None;
    }
    let futs = index_bytes.chunks_exact(20).map(|slice| {
        let mut arr = [0u8; 20];
        arr.copy_from_slice(slice);
        async move {
            let id = Id::from_bytes(arr).ok()?;
            tokio::time::timeout(DHT_OP_TIMEOUT, dht.get_immutable(id))
                .await
                .ok()?
        }
    });
    let parts = futures_util::future::join_all(futs).await;
    let mut out = Vec::with_capacity(parts.len() * DHT_CHUNK_BYTES);
    for part in parts {
        let data = part?;
        if out.len().saturating_add(data.len()) > MAX_DHT_RAW_PNG_BYTES {
            return None;
        }
        out.extend_from_slice(&data);
    }
    if !sha256_hex(&out).eq_ignore_ascii_case(expected_sha256) {
        return None;
    }
    Some(out)
}

pub async fn publish_with_dht(
    dht: &AsyncDht,
    clean_name: &str,
    model: &str,
    skin_bytes: Option<&[u8]>,
    skin_cdn: Option<String>,
    cape_bytes: Option<&[u8]>,
    cape_cdn: Option<String>,
) -> Result<(), String> {
    let clean = auth::validate_player_name(clean_name)?;
    let norm_model = if model == "slim" { "slim" } else { "classic" };

    let mut rec = CommunitySkinRecord {
        v: 1,
        name: clean.clone(),
        ts: now_secs(),
        model: norm_model.to_string(),
        skin_sha256: None,
        skin_cdn: None,
        skin_idx: None,
        cape_sha256: None,
        cape_cdn: None,
        cape_idx: None,
        owner_pk: None,
        owner_sig: None,
    };

    if let Some(bytes) = skin_bytes {
        if let Some(cdn) = skin_cdn.filter(|u| is_allowed_cdn_url(u)) {
            rec.skin_sha256 = Some(sha256_hex(bytes));
            rec.skin_cdn = Some(cdn);
        } else if let Some(dht_png) = prepare_dht_skin_bytes(bytes) {
            rec.skin_sha256 = Some(sha256_hex(&dht_png));
            if let Ok(idx_hex) = put_indexed_chunks_with_dht(dht, &dht_png).await {
                rec.skin_idx = Some(idx_hex);
            }
        }
    }

    if let Some(bytes) = cape_bytes {
        if let Some(cdn) = cape_cdn.filter(|u| is_allowed_cdn_url(u)) {
            rec.cape_sha256 = Some(sha256_hex(bytes));
            rec.cape_cdn = Some(cdn);
        } else if let Some(dht_png) = prepare_dht_cape_bytes(bytes) {
            rec.cape_sha256 = Some(sha256_hex(&dht_png));
            if let Ok(idx_hex) = put_indexed_chunks_with_dht(dht, &dht_png).await {
                rec.cape_idx = Some(idx_hex);
            }
        }
    }

    if let Some(owner_key) = local_owner_key() {
        sign_record_with_key(&mut rec, &owner_key);
    }

    let payload = serde_json::to_vec(&rec).map_err(|e| e.to_string())?;
    if payload.len() > 980 {
        return Err("Community skin manifest exceeds BEP-44 1000-byte limit".into());
    }

    let signer = signing_key_for_player(&clean);
    let pub_bytes = signer.verifying_key().to_bytes();
    let existing_seq = tokio::time::timeout(
        DHT_OP_TIMEOUT,
        dht.get_mutable_most_recent(&pub_bytes, Some(SALT_SKIN_V1)),
    )
    .await
    .ok()
    .flatten()
    .map(|item| item.seq())
    .unwrap_or(0);

    let now_min = (now_secs() / 60) as i64;
    let max_sane_seq = now_min.saturating_add(FUTURE_SEQ_TOLERANCE_MINS);
    let safe_existing = if existing_seq <= max_sane_seq {
        existing_seq
    } else {
        0
    };
    let next_seq = now_min.max(safe_existing.saturating_add(1));
    let item = MutableItem::new(signer, &payload, next_seq, Some(SALT_SKIN_V1));
    let cas = if safe_existing > 0 {
        Some(safe_existing)
    } else {
        None
    };

    tokio::time::timeout(DHT_OP_TIMEOUT, dht.put_mutable(item, cas))
        .await
        .map_err(|_| "DHT mutable skin publish timed out".to_string())?
        .map_err(|e| format!("DHT mutable skin publish failed: {e}"))?;

    Ok(())
}

pub async fn resolve_with_dht(dht: &AsyncDht, clean_name: &str) -> Option<ResolvedCommunitySkin> {
    let clean = auth::validate_player_name(clean_name).ok()?;
    let signer = signing_key_for_player(&clean);
    let pub_bytes = signer.verifying_key().to_bytes();

    let item = tokio::time::timeout(
        DHT_OP_TIMEOUT,
        dht.get_mutable_most_recent(&pub_bytes, Some(SALT_SKIN_V1)),
    )
    .await
    .ok()??;

    let max_sane_seq = ((now_secs() / 60) as i64).saturating_add(FUTURE_SEQ_TOLERANCE_MINS);
    let key_lower = clean.to_ascii_lowercase();
    if !accept_monotonic_seq(&key_lower, item.seq(), max_sane_seq) {
        return None;
    }

    let rec: CommunitySkinRecord = serde_json::from_slice(item.value()).ok()?;
    if rec.v != 1 || !rec.name.eq_ignore_ascii_case(&clean) {
        return None;
    }
    if rec.ts > now_secs().saturating_add(FUTURE_TS_TOLERANCE_SECS) {
        return None;
    }
    if !check_tofu_store(&key_lower, &rec) {
        return None;
    }

    let mut skin_bytes: Option<Vec<u8>> = None;
    if let Some(ref want_sha) = rec.skin_sha256 {
        let fetched = if let Some(ref cdn) = rec.skin_cdn {
            fetch_cdn_bytes_strict(cdn, MAX_REMOTE_TEXTURE_BYTES)
                .await
                .filter(|b| sha256_hex(b).eq_ignore_ascii_case(want_sha))
        } else if let Some(ref idx) = rec.skin_idx {
            fetch_indexed_chunks_with_dht(dht, idx, want_sha).await
        } else {
            None
        };
        if let Some(bytes) = fetched {
            if skins::validate_skin_png(&bytes).is_ok() {
                skin_bytes = Some(bytes);
            }
        }
    }

    let mut cape_bytes: Option<Vec<u8>> = None;
    if let Some(ref want_sha) = rec.cape_sha256 {
        let fetched = if let Some(ref cdn) = rec.cape_cdn {
            fetch_cdn_bytes_strict(cdn, MAX_REMOTE_TEXTURE_BYTES)
                .await
                .filter(|b| sha256_hex(b).eq_ignore_ascii_case(want_sha))
        } else if let Some(ref idx) = rec.cape_idx {
            fetch_indexed_chunks_with_dht(dht, idx, want_sha).await
        } else {
            None
        };
        if let Some(bytes) = fetched {
            if let Ok((_, _, norm)) = skins::validate_and_normalize_cape_png(&bytes) {
                cape_bytes = Some(norm);
            }
        }
    }

    if skin_bytes.is_none() && cape_bytes.is_none() {
        return None;
    }

    Some(ResolvedCommunitySkin {
        model: if rec.model == "slim" {
            "slim".into()
        } else {
            "classic".into()
        },
        skin_bytes,
        cape_bytes,
    })
}

fn read_disk_cache(key: &str) -> Option<ResolvedCommunitySkin> {
    let dir = cache_dir();
    let meta: DiskCacheMeta = store::read_json(&dir.join(format!("{key}.json")))?;
    if now_secs().saturating_sub(meta.cached_at_secs) > POSITIVE_CACHE_TTL.as_secs() {
        return None;
    }
    let skin_bytes = meta.skin_sha256.as_deref().and_then(|h| {
        mojang::validate_hex_hash(h, 64).ok()?;
        let b = store::read_file_bounded(&dir.join(format!("{h}.png")), MAX_REMOTE_TEXTURE_BYTES).ok()?;
        skins::validate_skin_png(&b).ok()?;
        Some(b)
    });
    let cape_bytes = meta.cape_sha256.as_deref().and_then(|h| {
        mojang::validate_hex_hash(h, 64).ok()?;
        let b = store::read_file_bounded(&dir.join(format!("{h}.png")), MAX_REMOTE_TEXTURE_BYTES).ok()?;
        let (_, _, norm) = skins::validate_and_normalize_cape_png(&b).ok()?;
        Some(norm)
    });
    if skin_bytes.is_none() && cape_bytes.is_none() {
        return None;
    }
    Some(ResolvedCommunitySkin {
        model: meta.model,
        skin_bytes,
        cape_bytes,
    })
}

fn write_disk_cache(key: &str, data: &ResolvedCommunitySkin) {
    let dir = cache_dir();
    let skin_sha = data.skin_bytes.as_deref().map(|b| {
        let h = sha256_hex(b);
        let _ = store::write_bytes_atomic(&dir.join(format!("{h}.png")), b);
        h
    });
    let cape_sha = data.cape_bytes.as_deref().map(|b| {
        let h = sha256_hex(b);
        let _ = store::write_bytes_atomic(&dir.join(format!("{h}.png")), b);
        h
    });
    let meta = DiskCacheMeta {
        cached_at_secs: now_secs(),
        model: data.model.clone(),
        skin_sha256: skin_sha,
        cape_sha256: cape_sha,
    };
    let _ = store::write_json(&dir.join(format!("{key}.json")), &meta);
}

/// Fire-and-forget publish of the active player's skin/cape to Mainline DHT
/// when `settings.skin_p2p_sync` is enabled.
pub fn spawn_publish_active(
    clean_name: String,
    model: String,
    skin_bytes: Option<Vec<u8>>,
    skin_cdn: Option<String>,
    cape_bytes: Option<Vec<u8>>,
    cape_cdn: Option<String>,
) {
    if !store::Settings::load().skin_p2p_sync {
        return;
    }
    if skin_bytes.is_none() && cape_bytes.is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let Ok(dht) = ensure_dht() else {
            return;
        };
        let _ = publish_with_dht(
            dht,
            &clean_name,
            &model,
            skin_bytes.as_deref(),
            skin_cdn,
            cape_bytes.as_deref(),
            cape_cdn,
        )
        .await;
    });
}

/// Resolve a remote player's Snowy community skin/cape via memory cache -> disk cache -> DHT.
pub async fn resolve_remote_player(raw_name: &str) -> Option<ResolvedCommunitySkin> {
    if !store::Settings::load().skin_p2p_sync {
        return None;
    }
    let clean = auth::validate_player_name(raw_name).ok()?;
    if is_player_blocked(&clean) {
        return None;
    }
    let key = clean.to_ascii_lowercase();

    if let Ok(map) = cache_map().lock() {
        if let Some(entry) = map.get(&key) {
            match entry {
                CacheEntry::Hit { at, data } if at.elapsed() < POSITIVE_CACHE_TTL => {
                    return Some(data.clone());
                }
                CacheEntry::Miss { at } if at.elapsed() < NEGATIVE_CACHE_TTL => {
                    return None;
                }
                _ => {}
            }
        }
    }

    let disk_key = key.clone();
    if let Ok(Some(disk)) = tokio::task::spawn_blocking(move || read_disk_cache(&disk_key)).await {
        if let Ok(mut map) = cache_map().lock() {
            map.insert(
                key,
                CacheEntry::Hit {
                    at: Instant::now(),
                    data: disk.clone(),
                },
            );
        }
        return Some(disk);
    }

    let dht = ensure_dht().ok()?;
    let resolved = resolve_with_dht(dht, &clean).await;
    if let Ok(mut map) = cache_map().lock() {
        if map.len() > 256 {
            map.clear();
        }
        match &resolved {
            Some(data) => {
                map.insert(
                    key.clone(),
                    CacheEntry::Hit {
                        at: Instant::now(),
                        data: data.clone(),
                    },
                );
            }
            None => {
                map.insert(key.clone(), CacheEntry::Miss { at: Instant::now() });
            }
        }
    }
    if let Some(ref data) = resolved {
        let k_write = key;
        let d_write = data.clone();
        let _ = tokio::task::spawn_blocking(move || write_disk_cache(&k_write, &d_write)).await;
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_png(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * (w as usize) + x) * 4;
                rgba[i] = ((x * 7 + y * 3) & 0xff) as u8;
                rgba[i + 1] = ((x * 5 + y * 11) & 0xff) as u8;
                rgba[i + 2] = 200;
                rgba[i + 3] = 255;
            }
        }
        skins::encode_png_rgba_pub(w, h, &rgba).unwrap()
    }

    #[test]
    fn cdn_allowlist_blocks_ssrf_and_accepts_trusted_hosts() {
        assert!(is_allowed_cdn_url("https://texture.laby.net/abcdef0123456789.png"));
        assert!(is_allowed_cdn_url("https://textures.minecraft.net/texture/abcdef0123456789"));
        assert!(!is_allowed_cdn_url("http://127.0.0.1:8080/secret.png"));
        assert!(!is_allowed_cdn_url("https://evil.example.com/skin.png"));
        assert!(!is_allowed_cdn_url("https://texture.laby.net/../admin"));
        assert!(!is_allowed_cdn_url("https://texture.laby.net/a.png?x=1"));
    }

    #[test]
    fn large_hd_skin_downscales_cleanly_to_dht_budget() {
        // High-entropy 256x256 PNG that exceeds 28 KB budget
        let mut rgba = vec![0u8; 256 * 256 * 4];
        let mut state: u32 = 0x1234_5678;
        for b in &mut rgba {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (state >> 24) as u8;
        }
        let big = skins::encode_png_rgba_pub(256, 256, &rgba).unwrap();
        assert!(big.len() > MAX_DHT_RAW_PNG_BYTES);

        let companion = prepare_dht_skin_bytes(&big).unwrap();
        assert!(companion.len() <= MAX_DHT_RAW_PNG_BYTES);
        let (w, h, _) = skins::validate_skin_png(&companion).unwrap();
        assert_eq!((w, h), (64, 64));
    }

    #[tokio::test]
    async fn local_testnet_bep44_publish_and_resolve_roundtrip() {
        let testnet = mainline::Testnet::new(4).unwrap();
        let host_dht = Dht::builder()
            .bootstrap(&testnet.bootstrap)
            .build()
            .unwrap()
            .as_async();
        let peer_dht = Dht::builder()
            .bootstrap(&testnet.bootstrap)
            .build()
            .unwrap()
            .as_async();

        let skin_png = make_png(64, 64);
        let cape_png = make_png(64, 32);

        publish_with_dht(
            &host_dht,
            "SnowyFriend",
            "slim",
            Some(&skin_png),
            None,
            Some(&cape_png),
            None,
        )
        .await
        .unwrap();

        let got = resolve_with_dht(&peer_dht, "snowyfriend")
            .await
            .expect("peer should resolve published BEP-44 skin & cape");
        assert_eq!(got.model, "slim");
        assert_eq!(got.skin_bytes.unwrap(), skin_png);
        assert_eq!(got.cape_bytes.unwrap(), cape_png);
    }

    #[test]
    fn monotonic_seq_blocks_rollback_and_future_poisoning() {
        let max_sane = 30_000_000i64;
        assert!(accept_monotonic_seq("seqtest_player", 100, max_sane));
        assert!(accept_monotonic_seq("seqtest_player", 100, max_sane));
        assert!(accept_monotonic_seq("seqtest_player", 105, max_sane));
        assert!(
            !accept_monotonic_seq("seqtest_player", 104, max_sane),
            "older seq must be rejected as rollback"
        );
        assert!(
            !accept_monotonic_seq("seqtest_player", i64::MAX, max_sane),
            "i64::MAX poisoning seq must be rejected"
        );
    }

    #[test]
    fn tofu_pins_verified_owner_and_blocks_hijack() {
        let owner = OwnerSigningKey::from_bytes(&[7u8; 32]);
        let attacker = OwnerSigningKey::from_bytes(&[9u8; 32]);
        let mut pins: BTreeMap<String, String> = BTreeMap::new();

        let mut rec1 = CommunitySkinRecord {
            v: 1,
            name: "SnowyHero".into(),
            ts: 1_700_000_000,
            model: "slim".into(),
            skin_sha256: Some("a".repeat(64)),
            skin_cdn: None,
            skin_idx: None,
            cape_sha256: None,
            cape_cdn: None,
            cape_idx: None,
            owner_pk: None,
            owner_sig: None,
        };
        sign_record_with_key(&mut rec1, &owner);
        let (ok1, pinned1) = verify_and_pin_tofu(&mut pins, "snowyhero", &rec1);
        assert!(ok1 && pinned1, "first verified owner must be accepted and pinned");

        // Same owner updates skin -> accepted
        let mut rec2 = rec1.clone();
        rec2.ts += 60;
        rec2.skin_sha256 = Some("b".repeat(64));
        sign_record_with_key(&mut rec2, &owner);
        let (ok2, pinned2) = verify_and_pin_tofu(&mut pins, "snowyhero", &rec2);
        assert!(ok2 && !pinned2, "legitimate owner update must be accepted");

        // Attacker signs with a different key -> rejected
        let mut hijack = rec2.clone();
        hijack.ts += 60;
        hijack.skin_sha256 = Some("c".repeat(64));
        sign_record_with_key(&mut hijack, &attacker);
        assert!(
            !verify_and_pin_tofu(&mut pins, "snowyhero", &hijack).0,
            "different signing key must be rejected after TOFU pin"
        );

        // Unsigned record after pin -> rejected
        let mut unsigned = rec2.clone();
        unsigned.owner_pk = None;
        unsigned.owner_sig = None;
        assert!(
            !verify_and_pin_tofu(&mut pins, "snowyhero", &unsigned).0,
            "unsigned downgrade must be rejected after TOFU pin"
        );
    }
}
