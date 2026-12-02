use crate::store;
use serde::{Deserialize, Serialize};
use sha1::Digest;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
fn is_public_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let oct = v4.octets();
    let is_cgnat = oct[0] == 100 && (oct[1] & 0xc0) == 64;
    !(v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || is_cgnat)
}

pub fn is_safe_redirect_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
    {
        return false;
    }
    if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => is_public_ipv4(v4),
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    return is_public_ipv4(v4);
                }
                !(v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80)
            }
        };
    }
    true
}

fn safe_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many HTTP redirects");
        }
        if !is_safe_redirect_url(attempt.url()) {
            let bad = attempt.url().to_string();
            return attempt.error(format!("Blocked unsafe redirect target: {bad}"));
        }
        attempt.follow()
    })
}

pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("RimeLauncher/", env!("CARGO_PKG_VERSION"), " (rimelauncher.vercel.app)"))
            .timeout(std::time::Duration::from_secs(120))
            .redirect(safe_redirect_policy())
            .build()
            .expect("reqwest client")
    })
}
fn dl_http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("RimeLauncher/", env!("CARGO_PKG_VERSION"), " (rimelauncher.vercel.app)"))
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(std::time::Duration::from_secs(60))
            .redirect(safe_redirect_policy())
            .build()
            .expect("reqwest client")
    })
}
#[derive(Deserialize, Serialize, Clone)]
pub struct ManifestVersion {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    pub url: String,
    #[serde(default)]
    pub sha1: Option<String>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Latest {
    pub release: String,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Manifest {
    #[serde(default)]
    pub latest: Option<Latest>,
    #[serde(default)]
    pub versions: Vec<ManifestVersion>,
}

const MAX_META_BYTES: usize = 16 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_NATIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_TOTAL_NATIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_NATIVE_ENTRIES: usize = 512;

pub fn validate_https_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| format!("Refusing non-HTTPS URL: {trimmed}"))?;
    if rest.is_empty()
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("Invalid HTTPS URL: {trimmed}"));
    }
    Ok(())
}

pub async fn fetch_bytes_retry(
    url: &str,
    ctx: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    validate_https_url(url)?;
    let mut last_err = String::new();
    for attempt in 0..3 {
        match http().get(url).send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_server_error() {
                    last_err = format!("{ctx} - HTTP {status}");
                    if attempt < 2 {
                        tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt as u64 + 1))).await;
                        continue;
                    }
                    return Err(last_err);
                }
                if !status.is_success() {
                    return Err(format!("{ctx} - HTTP {status}"));
                }
                if let Some(cl) = resp.content_length() {
                    if cl > max_bytes as u64 {
                        return Err(format!("{ctx} - response exceeds size limit ({cl} bytes)"));
                    }
                }
                use futures_util::StreamExt;
                let mut stream = resp.bytes_stream();
                let mut buf = Vec::new();
                let mut stream_err = None;
                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(c) => {
                            if buf.len().saturating_add(c.len()) > max_bytes {
                                return Err(format!("{ctx} - response exceeds {max_bytes} byte limit"));
                            }
                            buf.extend_from_slice(&c);
                        }
                        Err(e) => {
                            stream_err = Some(format!("{ctx} - failed to read data ({e})"));
                            break;
                        }
                    }
                }
                if let Some(e) = stream_err {
                    last_err = e;
                } else {
                    return Ok(buf);
                }
            }
            Err(e) => last_err = format!("{ctx} - check your connection ({e})"),
        }
    }
    Err(last_err)
}

pub async fn fetch_json_retry<T: for<'de> Deserialize<'de>>(
    url: &str,
    ctx: &str,
) -> Result<T, String> {
    let bytes = fetch_bytes_retry(url, ctx, MAX_META_BYTES).await?;
    serde_json::from_slice::<T>(&bytes).map_err(|e| format!("{ctx} - invalid JSON ({e})"))
}

pub async fn post_json_retry<B: Serialize, T: for<'de> Deserialize<'de>>(
    url: &str,
    body: &B,
    ctx: &str,
) -> Result<T, String> {
    validate_https_url(url)?;
    let mut last_err = String::new();
    for attempt in 0..3 {
        match http().post(url).json(body).send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_server_error() {
                    last_err = format!("{ctx} - HTTP {status}");
                    if attempt < 2 {
                        tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt as u64 + 1))).await;
                        continue;
                    }
                    return Err(last_err);
                }
                if !status.is_success() {
                    return Err(format!("{ctx} - HTTP {status}"));
                }
                if let Some(cl) = resp.content_length() {
                    if cl > MAX_META_BYTES as u64 {
                        return Err(format!("{ctx} - response exceeds size limit ({cl} bytes)"));
                    }
                }
                use futures_util::StreamExt;
                let mut stream = resp.bytes_stream();
                let mut buf = Vec::new();
                let mut stream_err = None;
                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(c) => {
                            if buf.len().saturating_add(c.len()) > MAX_META_BYTES {
                                return Err(format!("{ctx} - response exceeds size limit"));
                            }
                            buf.extend_from_slice(&c);
                        }
                        Err(e) => {
                            stream_err = Some(format!("{ctx} - failed to read data ({e})"));
                            break;
                        }
                    }
                }
                if let Some(e) = stream_err {
                    last_err = e;
                } else {
                    return serde_json::from_slice::<T>(&buf)
                        .map_err(|e| format!("{ctx} - invalid JSON ({e})"));
                }
            }
            Err(e) => last_err = format!("{ctx} - check your connection ({e})"),
        }
    }
    Err(last_err)
}

pub async fn fetch_text_retry(url: &str, ctx: &str) -> Result<String, String> {
    let bytes = fetch_bytes_retry(url, ctx, MAX_META_BYTES).await?;
    String::from_utf8(bytes).map_err(|e| format!("{ctx} - invalid UTF-8 ({e})"))
}
pub async fn fetch_manifest() -> Result<Manifest, String> {
    fetch_json_retry(
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        "Failed to load the version list",
    )
    .await
}
#[derive(Deserialize, Serialize, Clone)]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    #[serde(rename = "inheritsFrom")]
    pub inherits_from: Option<String>,
    pub arguments: Option<Args>,
    #[serde(rename = "minecraftArguments")]
    pub legacy_args: Option<String>,
    #[serde(default)]
    pub libraries: Vec<Lib>,
    #[serde(rename = "assetIndex")]
    pub asset_index: Option<AssetIndex>,
    pub assets: Option<String>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaVersion>,
    pub downloads: Option<Downloads>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Args {
    #[serde(default)]
    pub game: Vec<ArgVal>,
    #[serde(default)]
    pub jvm: Vec<ArgVal>,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(untagged)]
pub enum ArgVal {
    S(String),
    Rule { rules: Vec<Rule>, value: ArgValue },
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(untagged)]
pub enum ArgValue {
    One(String),
    Many(Vec<String>),
}
impl ArgValue {
    pub fn to_strings(&self) -> Vec<String> {
        match self {
            ArgValue::One(s) => vec![s.clone()],
            ArgValue::Many(v) => v.clone(),
        }
    }
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Rule {
    pub action: String,
    pub os: Option<OsRule>,
    pub features: Option<serde_json::Map<String, serde_json::Value>>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct OsRule {
    pub name: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Lib {
    pub name: String,
    pub url: Option<String>,
    pub downloads: Option<LibDownloads>,
    pub rules: Option<Vec<Rule>>,
    pub natives: Option<serde_json::Map<String, serde_json::Value>>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct LibDownloads {
    pub artifact: Option<Artifact>,
    pub classifiers: Option<BTreeMap<String, Artifact>>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Artifact {
    pub path: Option<String>,
    pub url: Option<String>,
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: u64,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct AssetIndex {
    pub id: String,
    pub url: String,
    pub sha1: Option<String>,
    #[serde(default, rename = "totalSize")]
    pub total_size: u64,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct JavaVersion {
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
    pub component: Option<String>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Downloads {
    pub client: Option<Artifact>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct AssetObjects {
    pub objects: BTreeMap<String, AssetObj>,
    #[serde(rename = "virtual", default)]
    pub is_virtual: Option<bool>,
    #[serde(rename = "mapToResources", default)]
    pub map_to_resources: Option<bool>,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct AssetObj {
    pub hash: String,
    #[serde(default)]
    pub size: u64,
}
/* Tên OS theo quy ước của Mojang: "windows" | "osx" | "linux". */
pub fn mojang_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}
/// Đường dẫn object asset dùng 2 ký tự đầu của hash - không panic nếu hash ngắn.
pub fn hash_prefix(hash: &str) -> &str {
    hash.get(..2).unwrap_or(hash)
}
fn arch_matches(a: &str) -> bool {
    match a {
        "x86" => cfg!(target_arch = "x86"),
        "arm64" | "aarch64" => cfg!(target_arch = "aarch64"),
        "x86_64" | "amd64" => cfg!(target_arch = "x86_64"),
        _ => true,
    }
}
pub fn rules_allow(rules: &Option<Vec<Rule>>) -> bool {
    match rules {
        None => true,
        Some(rs) => {
            let mut allowed = false;
            let mut matched = false;
            for r in rs {
                if r.features.is_some() {
                    continue;
                }
                let applies = match &r.os {
                    Some(os) => {
                        os.name.as_deref().is_none_or(|n| n == mojang_os())
                            && os.arch.as_deref().is_none_or(arch_matches)
                    }
                    None => true,
                };
                if applies {
                    matched = true;
                    allowed = r.action == "allow";
                }
            }
            matched && allowed
        }
    }
}
pub fn coords_rel_path(coords: &str) -> String {
    let parts: Vec<&str> = coords.split(':').collect();
    let group = parts.first().copied().unwrap_or("");
    let artifact = parts.get(1).copied().unwrap_or("");
    let version_raw = parts.get(2).copied().unwrap_or("");
    let classifier_raw = parts.get(3).copied().unwrap_or("");
    let ext = coords
        .rsplit_once('@')
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| "jar".to_string());
    /* `@zip` là phần mở rộng của file, KHÔNG phải một phần của version -
       nếu không tách ra, path thành .../1.0@zip/artifact-1.0@zip.zip. */
    let version = version_raw.split('@').next().unwrap_or(version_raw);
    let classifier = classifier_raw.split('@').next().unwrap_or(classifier_raw);
    let file = if classifier.is_empty() {
        format!("{artifact}-{version}.{ext}")
    } else {
        format!("{artifact}-{version}-{classifier}.{ext}")
    };
    format!(
        "{}/{}/{}/{}",
        group.replace('.', "/"),
        artifact,
        version,
        file
    )
}
pub fn lib_rel_path(lib: &Lib) -> Option<String> {
    if let Some(d) = &lib.downloads {
        if let Some(a) = &d.artifact {
            if let Some(p) = &a.path {
                return Some(p.clone());
            }
        }
    }
    Some(coords_rel_path(&lib.name))
}
pub fn lib_url(lib: &Lib, rel: &str) -> String {
    if let Some(d) = &lib.downloads {
        if let Some(a) = &d.artifact {
            if let Some(u) = &a.url {
                if !u.is_empty() {
                    return u.clone();
                }
            }
        }
    }
    let base = lib
        .url
        .clone()
        .unwrap_or_else(|| "https://libraries.minecraft.net/".into());
    let base = base.trim_end_matches('/');
    format!("{base}/{rel}")
}
/// Validate a single path segment (version id, asset index id, etc.).
pub fn validate_single_segment(seg: &str) -> Result<(), String> {
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || seg.contains("..")
        || seg.contains('/')
        || seg.contains('\\')
        || seg.contains('\0')
        || seg.contains(':')
    {
        return Err(format!("Invalid identifier: {seg}"));
    }
    Ok(())
}

/// Validate a relative path from a remote manifest (library rel path, asset name).
pub fn validate_safe_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') || rel.contains('\0') {
        return Err(format!("Unsafe relative path: {rel}"));
    }
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::Normal(s) => {
                let st = s.to_string_lossy();
                if st.contains(':') {
                    return Err(format!("Unsafe path component: {rel}"));
                }
            }
            _ => return Err(format!("Unsafe relative path: {rel}")),
        }
    }
    Ok(())
}

pub fn validate_hex_hash(hash: &str, expected_len: usize) -> Result<(), String> {
    if hash.len() != expected_len || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Invalid hash: {hash}"));
    }
    Ok(())
}

pub fn sha256_of(path: &Path) -> Option<String> {
    use sha2::Digest as _;
    let mut f = fs::File::open(path).ok()?;
    let mut h = sha2::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

pub fn sha512_of(path: &Path) -> Option<String> {
    use sha2::Digest as _;
    let mut f = fs::File::open(path).ok()?;
    let mut h = sha2::Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

pub async fn load_version_json(id: &str) -> Result<VersionJson, String> {
    validate_single_segment(id)?;
    let dir = store::root().join("versions").join(id);
    let path = dir.join(format!("{id}.json"));
    if path.exists() {
        return store::read_json::<VersionJson>(&path).ok_or_else(|| format!("Invalid JSON: {id}"));
    }
    let manifest = fetch_manifest().await?;
    let mv = manifest
        .versions
        .iter()
        .find(|v| v.id == id)
        .ok_or_else(|| format!("Version {id} not found"))?
        .clone();
    let raw = fetch_bytes_retry(
        &mv.url,
        &format!("Failed to load version data for {id}"),
        MAX_META_BYTES,
    )
    .await?;
    if let Some(exp_sha1) = mv.sha1.as_deref().filter(|s| !s.is_empty()) {
        validate_hex_hash(exp_sha1, 40)?;
        let mut h = sha1::Sha1::new();
        h.update(&raw);
        let actual = hex::encode(h.finalize());
        if !actual.eq_ignore_ascii_case(exp_sha1) {
            return Err(format!("Version JSON SHA-1 mismatch for {id}"));
        }
    }
    let vj: VersionJson =
        serde_json::from_slice(&raw).map_err(|e| format!("Invalid version JSON for {id}: {e}"))?;
    if vj.id != id {
        return Err(format!("Version JSON id mismatch: expected {id}, got {}", vj.id));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    store::write_json(&path, &vj)?;
    Ok(vj)
}
pub async fn resolve_chain(id: &str) -> Result<(VersionJson, Vec<VersionJson>), String> {
    let child = load_version_json(id).await?;
    let mut parents = Vec::new();
    let mut cur = child.inherits_from.clone();
    let mut seen = BTreeSet::new();
    seen.insert(id.to_string());
    while let Some(pid) = cur {
        if !seen.insert(pid.clone()) {
            break;
        }
        let pj = load_version_json(&pid).await?;
        cur = pj.inherits_from.clone();
        parents.push(pj);
    }
    Ok((child, parents))
}
fn lib_coord_key(coords: &str) -> String {
    let base = coords.split('@').next().unwrap_or(coords);
    let parts: Vec<&str> = base.split(':').collect();
    let group = parts.first().copied().unwrap_or("");
    let artifact = parts.get(1).copied().unwrap_or("");
    let classifier = parts.get(3).copied().unwrap_or("");
    format!("{group}:{artifact}:{classifier}")
}
pub fn merged_libraries(chain: &[VersionJson]) -> Vec<Lib> {
    let mut out: Vec<Lib> = Vec::new();
    let mut seen_coords = BTreeSet::new();
    let mut seen_rel = BTreeSet::new();
    for vj in chain {
        for lib in &vj.libraries {
            if !rules_allow(&lib.rules) {
                continue;
            }
            if let Some(rel) = lib_rel_path(lib) {
                let has_natives = lib.natives.is_some();
                if has_natives {
                    if seen_rel.insert(format!("nat:{rel}")) {
                        out.push(lib.clone());
                    }
                } else {
                    let ckey = lib_coord_key(&lib.name);
                    let dedup_key = if ckey == "::" { rel } else { ckey };
                    if seen_coords.insert(dedup_key) {
                        out.push(lib.clone());
                    }
                }
            }
        }
    }
    out
}
pub fn sha1_of(path: &Path) -> Option<String> {
    /* Stream - JRE/Forge installer có thể vài trăm MB, đọc cả file vào RAM
       mỗi lần check thì tốn bộ nhớ vô lý. */
    let mut f = fs::File::open(path).ok()?;
    let mut h = sha1::Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}
pub async fn download_file<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    url: &str,
    dest: &Path,
    stage: &str,
    label: &str,
    expected_sha1: Option<&str>,
) -> Result<(), String> {
    validate_https_url(url)?;
    if let Some(s) = expected_sha1 {
        validate_hex_hash(s, 40)?;
    }
    if dest.exists() {
        match expected_sha1 {
            Some(s) => {
                if sha1_of(dest)
                    .as_deref()
                    .map(|h| h.eq_ignore_ascii_case(s))
                    .unwrap_or(false)
                {
                    return Ok(());
                }
            }
            None => {
                // File tồn tại nhưng rỗng (tải hở dang) thì tải lại.
                if fs::metadata(dest).map(|m| m.len() > 0).unwrap_or(false) {
                    return Ok(());
                }
            }
        }
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut last_err = String::new();
    for _ in 0..3 {
        match stream_to_file(app, url, dest, stage, label, expected_sha1).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = e;
                let _ = fs::remove_file(dest);
            }
        }
    }
    Err(last_err)
}
async fn stream_to_file<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    url: &str,
    dest: &Path,
    stage: &str,
    label: &str,
    expected_sha1: Option<&str>,
) -> Result<(), String> {
    let resp = dl_http().get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("{url} -> HTTP {}", resp.status()));
    }
    let total = resp.content_length().unwrap_or(0);
    if total > MAX_DOWNLOAD_BYTES {
        return Err(format!("{label} exceeds maximum download size ({total} bytes)"));
    }
    /* Unique .part-{seq} per stream so concurrent downloads never race on the same temp file. */
    let part = PathBuf::from(format!(
        "{}.part-{}-{}",
        dest.to_string_lossy(),
        std::process::id(),
        store::next_seq()
    ));
    let mut file = fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let mut hasher = sha1::Sha1::new();
    let started = std::time::Instant::now();
    let mut last_tick = started;
    let emit_chunks = stage != "assets";
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
        let c = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&part);
                return Err(e.to_string());
            }
        };
        done += c.len() as u64;
        if done > MAX_DOWNLOAD_BYTES {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(format!("{label} exceeded maximum download size"));
        }
        hasher.update(&c);
        if let Err(e) = file.write_all(&c) {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(e.to_string());
        }
        if emit_chunks && last_tick.elapsed() >= std::time::Duration::from_millis(90) {
            last_tick = std::time::Instant::now();
            let secs = started.elapsed().as_secs_f64().max(0.05);
            let speed = (done as f64 / secs) as u64;
            store::emit_progress_bytes(
                app,
                stage,
                done,
                total,
                Some(done),
                (total > 0).then_some(total),
                Some(speed),
                label,
            );
        }
    }
    if emit_chunks && total > 0 {
        let secs = started.elapsed().as_secs_f64().max(0.05);
        let speed = (done as f64 / secs) as u64;
        store::emit_progress_bytes(
            app,
            stage,
            done,
            total,
            Some(done),
            Some(total),
            Some(speed),
            label,
        );
    }
    file.flush().ok();
    drop(file);
    if let Some(s) = expected_sha1 {
        if !hex::encode(hasher.finalize()).eq_ignore_ascii_case(s) {
            let _ = fs::remove_file(&part);
            return Err(format!("SHA1 mismatch: {label}"));
        }
    }
    if let Ok(meta) = fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(&part);
            return Err(format!("Refusing to overwrite symlink: {}", dest.display()));
        }
        let _ = fs::remove_file(dest);
    }
    if let Err(e) = fs::rename(&part, dest) {
        let _ = fs::remove_file(&part);
        return Err(e.to_string());
    }
    Ok(())
}
pub async fn download_libraries<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    libs: &[Lib],
) -> Result<(), String> {
    let root = store::root();
    let total = libs.len() as u64;
    for (i, lib) in libs.iter().enumerate() {
        if !rules_allow(&lib.rules) {
            continue;
        }
        if lib
            .downloads
            .as_ref()
            .map(|d| d.artifact.is_none())
            .unwrap_or(false)
        {
            continue;
        }
        let rel = lib_rel_path(lib).ok_or("Invalid library")?;
        validate_safe_rel_path(&rel)?;
        let dest = root.join("libraries").join(&rel);
        let url = lib_url(lib, &rel);
        download_file(
            app,
            &url,
            &dest,
            "libraries",
            &rel,
            lib.downloads
                .as_ref()
                .and_then(|d| d.artifact.as_ref())
                .and_then(|a| a.sha1.as_deref()),
        )
        .await?;
        store::emit_progress(app, "libraries", (i + 1) as u64, total, &rel);
    }
    Ok(())
}
pub async fn ensure_version_installed<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    id: &str,
) -> Result<(), String> {
    validate_single_segment(id)?;
    store::emit_progress(app, "manifest", 0, 1, id);
    let (child, parents) = resolve_chain(id).await?;
    let root = store::root();
    let vdir = root.join("versions").join(id);
    fs::create_dir_all(&vdir).map_err(|e| e.to_string())?;
    let mut chain_all = vec![child.clone()];
    chain_all.extend(parents.iter().cloned());
    for vj in &chain_all {
        validate_single_segment(&vj.id)?;
        if let Some(client) = vj.downloads.as_ref().and_then(|d| d.client.clone()) {
            let dest = vdir.join(format!("{}.jar", vj.id));
            download_file(
                app,
                client.url.as_deref().unwrap_or(""),
                &dest,
                "client",
                &vj.id,
                client.sha1.as_deref(),
            )
            .await?;
        }
    }
    let libs = merged_libraries(&chain_all);
    download_libraries(app, &libs).await?;
    let natives_dir = vdir.join("natives");
    fs::create_dir_all(&natives_dir).map_err(|e| e.to_string())?;
    for lib in &libs {
        if !rules_allow(&lib.rules) {
            continue;
        }
        let Some(nat) = &lib.natives else { continue };
        let Some(classifier) = nat.get(mojang_os()).and_then(|v| v.as_str()) else {
            continue;
        };
        let classifier = classifier.replace(
            "${arch}",
            if cfg!(target_pointer_width = "64") { "64" } else { "32" },
        );
        let classifier = classifier.as_str();
        let Some(art) = lib
            .downloads
            .as_ref()
            .and_then(|d| d.classifiers.as_ref())
            .and_then(|c| c.get(classifier))
            .cloned()
        else {
            continue;
        };
        let rel = art
            .path
            .clone()
            .unwrap_or_else(|| coords_rel_path(&format!("{}:{}", lib.name, classifier)));
        validate_safe_rel_path(&rel)?;
        let jar = root.join("libraries").join(&rel);
        let url = art.url.clone().unwrap_or_else(|| {
            let base = lib
                .url
                .clone()
                .unwrap_or_else(|| "https://libraries.minecraft.net/".into());
            format!("{}/{}", base.trim_end_matches('/'), rel)
        });
        download_file(app, &url, &jar, "natives", &rel, art.sha1.as_deref()).await?;
        extract_natives(&jar, &natives_dir)?;
    }
    let ai = chain_all.iter().find_map(|v| v.asset_index.clone());
    if let Some(ai) = ai {
        validate_single_segment(&ai.id)?;
        let idx_path = root
            .join("assets")
            .join("indexes")
            .join(format!("{}.json", ai.id));
        download_file(
            app,
            &ai.url,
            &idx_path,
            "assets",
            &format!("index {}", ai.id),
            ai.sha1.as_deref(),
        )
        .await?;
        let idx: AssetObjects = store::read_json(&idx_path).ok_or("Invalid asset index")?;
        let mut unique_objects: BTreeMap<String, (String, std::path::PathBuf, String, u64)> =
            BTreeMap::new();
        for (name, obj) in &idx.objects {
            validate_safe_rel_path(name)?;
            let norm_hash = obj.hash.to_ascii_lowercase();
            validate_hex_hash(&norm_hash, 40)?;
            unique_objects.entry(norm_hash.clone()).or_insert_with(|| {
                (
                    name.clone(),
                    root.join("assets")
                        .join("objects")
                        .join(hash_prefix(&norm_hash))
                        .join(&norm_hash),
                    format!(
                        "https://resources.download.minecraft.net/{}/{}",
                        hash_prefix(&norm_hash),
                        norm_hash
                    ),
                    obj.size,
                )
            });
        }
        let total = unique_objects.len() as u64;
        let bytes_total: u64 = unique_objects.values().map(|o| o.3).sum();
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        let done_ct = Arc::new(AtomicU64::new(0));
        let bytes_done_ct = Arc::new(AtomicU64::new(0));
        let net_bytes_ct = Arc::new(AtomicU64::new(0));
        let assets_started = std::time::Instant::now();
        let app_c = app.clone();
        use futures_util::StreamExt;
        let tasks = unique_objects
            .into_iter()
            .map(move |(hash, (name, dest, url, sz))| {
                let app = app_c.clone();
                let done_ct = done_ct.clone();
                let bytes_done_ct = bytes_done_ct.clone();
                let net_bytes_ct = net_bytes_ct.clone();
                async move {
                    let asset_ok = fs::metadata(&dest)
                        .map(|m| m.is_file() && m.len() > 0 && (sz == 0 || m.len() == sz))
                        .unwrap_or(false);
                    if !asset_ok {
                        download_file(&app, &url, &dest, "assets", &name, Some(&hash)).await?;
                        net_bytes_ct.fetch_add(sz, Ordering::Relaxed);
                    }
                    let d = done_ct.fetch_add(1, Ordering::Relaxed) + 1;
                    let bd = bytes_done_ct.fetch_add(sz, Ordering::Relaxed) + sz;
                    if d.is_multiple_of(16) || d == total {
                        let net = net_bytes_ct.load(Ordering::Relaxed);
                        let secs = assets_started.elapsed().as_secs_f64().max(0.05);
                        let spd = if net > 0 {
                            Some((net as f64 / secs) as u64)
                        } else {
                            None
                        };
                        store::emit_progress_bytes(
                            &app,
                            "assets",
                            d,
                            total,
                            (bytes_total > 0).then_some(bd),
                            (bytes_total > 0).then_some(bytes_total),
                            spd,
                            &name,
                        );
                    }
                    Ok::<(), String>(())
                }
            });
        let results: Vec<Result<(), String>> = futures_util::stream::iter(tasks)
            .buffer_unordered(8)
            .collect()
            .await;
        for r in results {
            r?;
        }
        store::emit_progress(app, "assets", total, total, "Done");
        if idx.is_virtual == Some(true) {
            link_index(
                &idx,
                &root,
                &root.join("assets").join("virtual").join(&ai.id),
            )?;
        }
        if idx.map_to_resources == Some(true) {
            link_index(&idx, &root, &store::game_dir().join("resources"))?;
        }
    }
    store::emit_progress(app, "done", 1, 1, "Ready");
    Ok(())
}
pub fn is_native_file_for_os(name: &str, os: &str) -> bool {
    if name.contains("META-INF") || name.ends_with('/') {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    match os {
        "windows" => lower.ends_with(".dll"),
        /* LWJGL 2 (1.8.9-1.12.2) ships .jnilib on macOS; LWJGL 3 uses .dylib. */
        "osx" => lower.ends_with(".dylib") || lower.ends_with(".jnilib"),
        _ => lower.ends_with(".so"),
    }
}

pub fn extract_natives(jar: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(jar).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if archive.len() > MAX_NATIVE_ENTRIES * 8 {
        return Err("Native archive contains too many entries".into());
    }
    let os = mojang_os();
    let mut extracted_count: usize = 0;
    let mut total_written: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if !entry.is_file() || entry.is_symlink() {
            continue;
        }
        let name = entry.name().to_string();
        if !is_native_file_for_os(&name, os) {
            continue;
        }
        extracted_count += 1;
        if extracted_count > MAX_NATIVE_ENTRIES {
            return Err("Too many native libraries in archive".into());
        }
        let file_name = name.rsplit('/').next().unwrap_or(&name);
        if validate_single_segment(file_name).is_err() {
            continue;
        }
        if entry.size() > MAX_NATIVE_BYTES {
            return Err(format!("Native library {file_name} exceeds size limit"));
        }
        let out_path = dest.join(file_name);
        if let Ok(meta) = fs::symlink_metadata(&out_path) {
            if meta.file_type().is_symlink() {
                let _ = fs::remove_file(&out_path);
            }
        }
        let mut out = fs::File::create(&out_path).map_err(|e| e.to_string())?;
        let rem = MAX_TOTAL_NATIVE_BYTES.saturating_sub(total_written);
        let cap = MAX_NATIVE_BYTES.min(rem);
        let mut bounded = entry.take(cap + 1);
        let written = std::io::copy(&mut bounded, &mut out).map_err(|e| e.to_string())?;
        if written > cap {
            drop(out);
            let _ = fs::remove_file(&out_path);
            return Err(format!("Native library {file_name} exceeded size limit"));
        }
        total_written = total_written.saturating_add(written);
    }
    Ok(())
}
fn link_index(idx: &AssetObjects, root: &Path, base: &Path) -> Result<(), String> {
    for (name, obj) in &idx.objects {
        validate_safe_rel_path(name)?;
        validate_hex_hash(&obj.hash, 40)?;
        let dest = base.join(name);
        if dest.is_symlink() || dest.exists() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let target = root
            .join("assets")
            .join("objects")
            .join(hash_prefix(&obj.hash))
            .join(&obj.hash);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &dest).map_err(|e| e.to_string())?;
        /* Windows: symlink cần quyền admin/Developer Mode -> copy thay thế.
           std::os::unix không tồn tại trên Windows nên phải cfg riêng. */
        #[cfg(windows)]
        fs::copy(&target, &dest).map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub fn installed_versions() -> BTreeSet<String> {
    let dir = store::root().join("versions");
    let mut out = BTreeSet::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                out.insert(e.file_name().to_string_lossy().to_string());
            }
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_filter_handles_macos_dylib_and_jnilib() {
        assert!(is_native_file_for_os("liblwjgl.dylib", "osx"));
        assert!(is_native_file_for_os("liblwjgl.jnilib", "osx"));
        assert!(!is_native_file_for_os("META-INF/liblwjgl.dylib", "osx"));
        assert!(!is_native_file_for_os("lwjgl.dll", "osx"));
        assert!(is_native_file_for_os("lwjgl64.dll", "windows"));
        assert!(is_native_file_for_os("liblwjgl.so", "linux"));
    }

    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn install_and_build_args_1_8_9() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        ensure_version_installed(&handle, "1.8.9").await.unwrap();
        let jar = store::root()
            .join("versions")
            .join("1.8.9")
            .join("1.8.9.jar");
        assert!(jar.exists(), "client jar 1.8.9 thiếu");
        let idx = store::root()
            .join("assets")
            .join("indexes")
            .join("1.8.json");
        assert!(idx.exists(), "asset index 1.8 thiếu");
        let objects = store::root().join("assets").join("objects");
        let has_objects = fs::read_dir(&objects)
            .map(|rd| rd.count() > 0)
            .unwrap_or(false);
        assert!(
            has_objects,
            "assets objects rỗng - 1.8.9 sẽ không có âm thanh"
        );
        let (child, parents) = resolve_chain("1.8.9").await.unwrap();
        let acc = crate::store::Account {
            id: "test".into(),
            name: "Tester".into(),
            uuid: "test-uuid".into(),
            kind: "offline".into(),
        };
        let profile = crate::store::Profile {
            id: "vanilla-1.8.9".into(),
            name: "Vanilla 1.8.9".into(),
            mc_version: "1.8.9".into(),
            version_id: "1.8.9".into(),
            loader: "vanilla".into(),
        };
        let settings = crate::store::Settings::default();
        let args = crate::launch::build_args(&child, &parents, &profile, &acc, &settings, None).unwrap();
        let joined = args.join(" ");
        assert!(
            joined.contains("net.minecraft.client.main.Main"),
            "main class sai"
        );
        assert!(
            joined.contains("versions/1.8.9/1.8.9.jar"),
            "client jar thiếu trên classpath"
        );
        assert!(joined.contains("--username Tester"), "username sai");
    }
    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn fabric_profile_build_args() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        ensure_version_installed(&handle, "26.3").await.unwrap();
        crate::loaders::install_fabric(&handle, "26.3", None)
            .await
            .unwrap();
        let dir = store::root().join("versions");
        let vid = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .find(|n| n.starts_with("fabric-loader-") && n.ends_with("-26.3"))
            .unwrap();
        let loader_jar = store::root()
            .join("libraries")
            .join("net")
            .join("fabricmc")
            .join("fabric-loader");
        assert!(loader_jar.exists(), "fabric-loader jar thiếu");
        let (child, parents) = resolve_chain(&vid).await.unwrap();
        assert_eq!(
            child.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        let acc = crate::store::Account {
            id: "test".into(),
            name: "Tester".into(),
            uuid: "test-uuid".into(),
            kind: "offline".into(),
        };
        let profile = crate::store::Profile {
            id: "fabric-26.3".into(),
            name: "Fabric 26.3".into(),
            mc_version: "26.3".into(),
            version_id: vid.clone(),
            loader: "fabric".into(),
        };
        let settings = crate::store::Settings::default();
        let args = crate::launch::build_args(&child, &parents, &profile, &acc, &settings, None).unwrap();
        let joined = args.join(" ");
        assert!(
            joined.contains("libraries/net/fabricmc/fabric-loader/"),
            "fabric-loader jar thiếu trên classpath"
        );
        assert!(joined.contains("KnotClient"), "main class fabric sai");
        assert!(
            joined.contains("--username Tester"),
            "game args kế thừa từ vanilla thiếu"
        );
        assert!(
            joined.contains("26.3.jar"),
            "client jar vanilla thiếu trên classpath"
        );
        let vanilla = resolve_chain("26.3").await.unwrap().0;
        assert_eq!(
            crate::java::required_major(&child, &parents),
            crate::java::required_major(&vanilla, &[]),
            "fabric phải kế thừa Java version từ vanilla"
        );
    }
    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn quilt_profile_build_args() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        ensure_version_installed(&handle, "26.3").await.unwrap();
        crate::loaders::install_quilt(&handle, "26.3", None)
            .await
            .unwrap();
        let dir = store::root().join("versions");
        let vid = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .find(|n| n.contains("quilt") && n.ends_with("-26.3"))
            .unwrap();
        let (child, parents) = resolve_chain(&vid).await.unwrap();
        let acc = crate::store::Account {
            id: "test".into(),
            name: "Tester".into(),
            uuid: "test-uuid".into(),
            kind: "offline".into(),
        };
        let profile = crate::store::Profile {
            id: "quilt-26.3".into(),
            name: "Quilt 26.3".into(),
            mc_version: "26.3".into(),
            version_id: vid.clone(),
            loader: "quilt".into(),
        };
        let args = crate::launch::build_args(
            &child,
            &parents,
            &profile,
            &acc,
            &crate::store::Settings::default(),
            None,
        )
        .unwrap();
        let joined = args.join(" ");
        assert!(
            joined.contains("--username Tester"),
            "game args kế thừa từ vanilla thiếu"
        );
        let vanilla = resolve_chain("26.3").await.unwrap().0;
        assert_eq!(
            crate::java::required_major(&child, &parents),
            crate::java::required_major(&vanilla, &[]),
            "quilt phải kế thừa Java version từ vanilla"
        );
    }
    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn forge_install_and_args() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        ensure_version_installed(&handle, "26.3").await.unwrap();
        let vid = match crate::loaders::install_forge(&handle, "26.3", None).await {
            Ok(v) => v,
            Err(e) => {
                if e.contains("not available for") {
                    eprintln!("== Bỏ qua: {e} ==");
                    return;
                }
                panic!("Forge install error: {e}");
            }
        };
        let (child, parents) = resolve_chain(&vid).await.unwrap();
        let acc = crate::store::Account {
            id: "test".into(),
            name: "Tester".into(),
            uuid: "test-uuid".into(),
            kind: "offline".into(),
        };
        let profile = crate::store::Profile {
            id: "forge-26.3".into(),
            name: "Forge 26.3".into(),
            mc_version: "26.3".into(),
            version_id: vid.clone(),
            loader: "forge".into(),
        };
        let args = crate::launch::build_args(
            &child,
            &parents,
            &profile,
            &acc,
            &crate::store::Settings::default(),
            None,
        )
        .unwrap();
        let joined = args.join(" ");
        assert!(
            joined.contains("--username Tester"),
            "game args kế thừa từ vanilla thiếu"
        );
    }
    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn neoforge_install_and_args() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        ensure_version_installed(&handle, "26.3").await.unwrap();
        let vid = match crate::loaders::install_neoforge(&handle, "26.3", None).await {
            Ok(v) => v,
            Err(e) => {
                if e.contains("not available for") {
                    eprintln!("== Bỏ qua: {e} ==");
                    return;
                }
                panic!("NeoForge install error: {e}");
            }
        };
        let (child, parents) = resolve_chain(&vid).await.unwrap();
        let acc = crate::store::Account {
            id: "test".into(),
            name: "Tester".into(),
            uuid: "test-uuid".into(),
            kind: "offline".into(),
        };
        let profile = crate::store::Profile {
            id: "neoforge-26.3".into(),
            name: "NeoForge 26.3".into(),
            mc_version: "26.3".into(),
            version_id: vid.clone(),
            loader: "neoforge".into(),
        };
        let args = crate::launch::build_args(
            &child,
            &parents,
            &profile,
            &acc,
            &crate::store::Settings::default(),
            None,
        )
        .unwrap();
        let joined = args.join(" ");
        assert!(
            joined.contains("--username Tester"),
            "game args kế thừa từ vanilla thiếu"
        );
    }
    #[tokio::test]
    #[ignore = "integration: tải + cài thật từ mạng, launch game - chạy tay bằng `cargo test -- --ignored`"]
    async fn full_launch_latest_release() {
        use std::process::Stdio;
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let m = fetch_manifest().await.unwrap();
        let mc = m
            .latest
            .as_ref()
            .map(|l| l.release.clone())
            .ok_or("manifest thiếu latest")
            .unwrap();
        eprintln!("== Cài {mc} ==");
        ensure_version_installed(&handle, &mc).await.unwrap();
        let pid = format!("vanilla-{mc}");
        let mut profiles = crate::store::load_profiles();
        if !profiles.iter().any(|p| p.id == pid) {
            profiles.push(crate::store::Profile {
                id: pid.clone(),
                name: format!("Vanilla {mc}"),
                mc_version: mc.clone(),
                version_id: mc.clone(),
                loader: "vanilla".into(),
            });
            crate::store::save_profiles(&profiles);
            let mut s = crate::store::Settings::load();
            s.active_profile = Some(pid.clone());
            s.save();
        }
        let profile = crate::store::load_profiles()
            .into_iter()
            .find(|p| p.id == pid)
            .unwrap();
        let (child, parents) = resolve_chain(&mc).await.unwrap();
        let major = crate::java::required_major(&child, &parents);
        let java_bin = crate::java::ensure_java(&handle, major).await.unwrap();
        eprintln!("== Java {major} OK: {} ==", java_bin.display());
        let accounts = crate::store::load_accounts();
        let account = accounts.first().cloned().ok_or("chưa có account").unwrap();
        let settings = crate::store::Settings::load();
        let args =
            crate::launch::build_args(&child, &parents, &profile, &account, &settings, None).unwrap();
        let instance = crate::store::game_dir();
        std::fs::create_dir_all(instance.join("mods")).unwrap();
        let log_path = crate::store::root().join("logs").join("game-test.log");
        let log_file = std::fs::File::create(&log_path).unwrap();
        let log_err = log_file.try_clone().unwrap();
        eprintln!("== Spawn game ==");
        let mut game = std::process::Command::new(&java_bin)
            .args(&args)
            .current_dir(&instance)
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err))
            .spawn()
            .unwrap();
        let mut ok = false;
        let mut crash_log = String::new();
        for i in 0..120 {
            if let Some(status) = game.try_wait().ok().flatten() {
                let _ = fs::read_to_string(&log_path).map(|t| {
                    let lines: Vec<&str> = t.lines().collect();
                    crash_log = lines[lines.len().saturating_sub(15)..].join("\n")
                });
                panic!("Game thoát sớm ({status}) sau {i}s - log:\n{crash_log}");
            }
            if let Ok(text) = fs::read_to_string(&log_path) {
                if text.contains("Setting user") && text.contains("Backend library: LWJGL") {
                    ok = true;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        let _ = game.kill();
        let _ = game.wait();
        assert!(
            ok,
            "game không vào được menu trong 120s - xem ~/.rimelauncher/logs/game-test.log"
        );
        eprintln!("== GAME VÀO MENU OK ==");
    }

    #[test]
    fn redirect_policy_blocks_http_and_private_hosts() {
        assert!(is_safe_redirect_url(&reqwest::Url::parse("https://cdn.modrinth.com/a.jar").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("http://cdn.modrinth.com/a.jar").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://127.0.0.1:8080/x").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://localhost/x").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://169.254.169.254/latest").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://10.0.0.1/internal").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://192.168.1.1/router").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://[::1]/x").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://[::ffff:127.0.0.1]/x").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://[::ffff:169.254.169.254]/latest").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://[::ffff:10.0.0.1]/internal").unwrap()));
        assert!(!is_safe_redirect_url(&reqwest::Url::parse("https://100.64.0.1/cgnat").unwrap()));
    }
}
