use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
static META_LOCK: Mutex<()> = Mutex::new(());
static STATE_LOCK: Mutex<()> = Mutex::new(());

pub fn root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".rimelauncher")
}

/// Carry accounts, profiles and installed versions over from the pre-rebrand
/// `.snowylauncher` folder. Must run before anything reads `root()`.
pub fn migrate_legacy_root() {
    let Some(home) = dirs::home_dir() else { return };
    let legacy = home.join(".snowylauncher");
    let current = root();
    if current.exists() || !legacy.is_dir() {
        return;
    }
    if let Err(e) = fs::rename(&legacy, &current) {
        eprintln!(
            "[store] failed to migrate {} -> {}: {}",
            legacy.display(),
            current.display(),
            e
        );
        return;
    }
    // A managed Java picked by the user is stored as an absolute path into the old folder.
    let settings_path = current.join("settings.json");
    let Ok(raw) = fs::read_to_string(&settings_path) else { return };
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw) else { return };
    let moved = v
        .get("java_path")
        .and_then(|j| j.as_str())
        .and_then(|j| Path::new(j).strip_prefix(&legacy).ok())
        .map(|rest| current.join(rest).to_string_lossy().into_owned());
    let Some(moved) = moved else { return };
    v["java_path"] = moved.into();
    if let Err(e) = write_json(&settings_path, &v) {
        eprintln!("[store] failed to rewrite java_path after migration: {}", e);
    }
}

/// Standard OS Minecraft directory (shared mode).
pub fn game_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        // Official Minecraft uses %APPDATA%\.minecraft (Roaming).
        let base = dirs::data_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));
        base.join(".minecraft")
    }
    #[cfg(target_os = "macos")]
    {
        let base = dirs::data_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));
        base.join("minecraft")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".minecraft")
    }
}

/// Sanitize a profile ID into a single safe directory name.
pub fn safe_profile_dir_name(id: &str) -> String {
    let cleaned: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "default".into()
    } else {
        cleaned
    }
}

/// Game directory for a specific profile (honors per-profile isolation).
pub fn game_dir_for_profile(profile_id: &str, settings: &Settings) -> PathBuf {
    if settings.isolate_profiles && !profile_id.trim().is_empty() {
        root()
            .join("instances")
            .join(safe_profile_dir_name(profile_id))
    } else {
        game_dir()
    }
}

/// Active game directory based on current settings & active profile.
pub fn active_game_dir() -> PathBuf {
    let settings = Settings::load();
    if settings.isolate_profiles {
        if let Some(pid) = settings.active_profile.as_deref() {
            if !pid.trim().is_empty() {
                return root().join("instances").join(safe_profile_dir_name(pid));
            }
        }
    }
    game_dir()
}

/// Short human-friendly path string (replaces $HOME with ~ on Unix/macOS).
pub fn display_path(path: &Path) -> String {
    #[cfg(not(windows))]
    if let Some(home) = dirs::home_dir() {
        if let Ok(rel) = path.strip_prefix(&home) {
            return format!("~/{}", rel.display());
        }
    }
    path.to_string_lossy().to_string()
}

pub fn bytes_to_ram_gb(bytes: u64) -> Option<u32> {
    if bytes == 0 {
        return None;
    }
    let gb = ((bytes as f64) / (1024.0 * 1024.0 * 1024.0))
        .round()
        .clamp(1.0, 1024.0) as u32;
    Some(gb)
}

/// Best-effort detection of host system RAM in GiB (zero external crates).
pub fn system_memory_gb() -> u32 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(info) = fs::read_to_string("/proc/meminfo") {
            for line in info.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        if let Some(gb) = bytes_to_ram_gb(kb.saturating_mul(1024)) {
                            return gb;
                        }
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                if let Ok(bytes) = s.trim().parse::<u64>() {
                    if let Some(gb) = bytes_to_ram_gb(bytes) {
                        return gb;
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatusEx {
            dw_length: u32,
            dw_memory_load: u32,
            ull_total_phys: u64,
            ull_avail_phys: u64,
            ull_total_page_file: u64,
            ull_avail_page_file: u64,
            ull_total_virtual: u64,
            ull_avail_virtual: u64,
            ull_avail_extended_virtual: u64,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
        }
        let mut stat = MemoryStatusEx {
            dw_length: core::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        if unsafe { GlobalMemoryStatusEx(&mut stat) } != 0 {
            if let Some(gb) = bytes_to_ram_gb(stat.ull_total_phys) {
                return gb;
            }
        }
    }
    16
}

pub fn clamp_max_ram(total_gb: u32) -> u32 {
    ((u64::from(total_gb) * 3) / 4).clamp(1, 32) as u32
}

/// Safe maximum RAM allocation (GiB) derived from host memory.
pub fn max_ram_gb() -> u32 {
    clamp_max_ram(system_memory_gb())
}

pub fn migrate_ram_auto(stored_ram_gb: f64) -> bool {
    (stored_ram_gb - 4.0).abs() < f64::EPSILON
}

pub fn ensure_dirs() {
    let gd = active_game_dir();
    for d in [
        root(),
        root().join("versions"),
        root().join("assets").join("indexes"),
        root().join("assets").join("objects"),
        root().join("libraries"),
        root().join("javas"),
        root().join("logs"),
        root().join("cache"),
        root().join("instances"),
        game_dir(),
        gd.clone(),
        gd.join("mods"),
        gd.join("resourcepacks"),
        gd.join("shaderpacks"),
    ] {
        let _ = fs::create_dir_all(d);
    }
}

#[derive(Clone, serde::Serialize)]
pub struct Progress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_bps: Option<u64>,
    pub msg: String,
}

pub fn emit_progress<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    stage: &str,
    done: u64,
    total: u64,
    msg: &str,
) {
    emit_progress_bytes(app, stage, done, total, None, None, None, msg);
}

#[allow(clippy::too_many_arguments)]
pub fn emit_progress_bytes<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    stage: &str,
    done: u64,
    total: u64,
    bytes_done: Option<u64>,
    bytes_total: Option<u64>,
    speed_bps: Option<u64>,
    msg: &str,
) {
    let _ = app.emit(
        "progress",
        Progress {
            stage: stage.to_string(),
            done,
            total,
            bytes_done,
            bytes_total,
            speed_bps,
            msg: msg.to_string(),
        },
    );
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    #[serde(default = "d_ram")]
    pub ram_gb: f64,
    #[serde(default = "d_true")]
    pub ram_auto: bool,
    #[serde(default)]
    pub jvm_args: String,
    #[serde(default)]
    pub java_path: String,
    #[serde(default)]
    pub isolate_profiles: bool,
    #[serde(default)]
    pub setup_done: bool,
    #[serde(default)]
    pub resolution: Option<(u32, u32)>,
    #[serde(default)]
    pub fullscreen: bool,
    #[serde(default = "d_true")]
    pub discord_rpc: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub discord_app_id: String,
    #[serde(default = "d_lang")]
    pub language: String,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub active_account: Option<String>,
    #[serde(default = "d_true")]
    pub perf_jvm: bool,
    #[serde(default = "d_true")]
    pub perf_gpu_env: bool,
    #[serde(default = "d_true")]
    pub perf_priority: bool,
    #[serde(default = "d_true")]
    pub perf_mc_options: bool,
    #[serde(default)]
    pub perf_mc_options_applied: bool,
    #[serde(default)]
    pub perf_mc_options_applied_profiles: Vec<String>,
    #[serde(default)]
    pub perf_win_gpu_pref: bool,
    #[serde(default)]
    pub perf_win_gpu_written: Vec<String>,
    #[serde(default)]
    pub perf_ultra: bool,
    #[serde(default)]
    pub perf_ultra_backup: Option<crate::mc_options::McOptions>,
    #[serde(default = "d_true")]
    pub hw_accel: bool,
    #[serde(default)]
    pub hw_accel_v2_migrated: bool,
    #[serde(default = "d_gc_mode")]
    pub perf_gc_mode: String,
    #[serde(default = "d_gc_pause")]
    pub perf_gc_pause_ms: u32,
    #[serde(default = "d_auto_str")]
    pub perf_xms_mode: String,
    #[serde(default = "d_true")]
    pub perf_str_dedup: bool,
    #[serde(default = "d_true")]
    pub perf_compact_headers: bool,
    #[serde(default = "d_shader_cache")]
    pub perf_shader_cache_gb: u32,
    #[serde(default = "d_true")]
    pub perf_glthread: bool,
    #[serde(default = "d_auto_str")]
    pub perf_prime_mode: String,
    #[serde(default = "d_on_launch")]
    pub perf_on_launch: String,
    #[serde(default = "d_true")]
    pub bridge_enabled: bool,
    #[serde(default = "d_true")]
    pub bridge_telemetry: bool,
    #[serde(default = "d_bridge_interval")]
    pub bridge_interval_ms: u32,
    #[serde(default = "d_true")]
    pub bridge_ingame_ui: bool,
    #[serde(default = "d_true")]
    pub bridge_hot_skin: bool,
    #[serde(default = "d_true")]
    pub bridge_hd_skins: bool,
    #[serde(default = "d_true")]
    pub bridge_auto_gc: bool,
    #[serde(default = "d_true")]
    pub skin_p2p_sync: bool,
    #[serde(default)]
    pub skin_sync_blocked: Vec<String>,
    #[serde(default)]
    pub last_renderer: Option<String>,
}

fn d_ram() -> f64 {
    4.0
}
fn d_true() -> bool {
    true
}
fn d_lang() -> String {
    "en-US".into()
}
fn d_gc_mode() -> String {
    "g1".into()
}
fn d_gc_pause() -> u32 {
    50
}
fn d_auto_str() -> String {
    "auto".into()
}
fn d_shader_cache() -> u32 {
    4
}
fn d_on_launch() -> String {
    "keep".into()
}
fn d_bridge_interval() -> u32 {
    1000
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ram_gb: 4.0,
            ram_auto: true,
            jvm_args: String::new(),
            java_path: String::new(),
            isolate_profiles: false,
            setup_done: false,
            resolution: None,
            fullscreen: false,
            discord_rpc: true,
            discord_app_id: String::new(),
            language: "en-US".into(),
            active_profile: None,
            active_account: None,
            perf_jvm: true,
            perf_gpu_env: true,
            perf_priority: true,
            perf_mc_options: true,
            perf_mc_options_applied: false,
            perf_mc_options_applied_profiles: Vec::new(),
            perf_win_gpu_pref: false,
            perf_win_gpu_written: Vec::new(),
            perf_ultra: false,
            perf_ultra_backup: None,
            hw_accel: true,
            hw_accel_v2_migrated: true,
            perf_gc_mode: "g1".into(),
            perf_gc_pause_ms: 50,
            perf_xms_mode: "auto".into(),
            perf_str_dedup: true,
            perf_compact_headers: true,
            perf_shader_cache_gb: 4,
            perf_glthread: true,
            perf_prime_mode: "auto".into(),
            perf_on_launch: "keep".into(),
            bridge_enabled: true,
            bridge_telemetry: true,
            bridge_interval_ms: 1000,
            bridge_ingame_ui: true,
            bridge_hot_skin: true,
            bridge_hd_skins: true,
            bridge_auto_gc: true,
            skin_p2p_sync: true,
            skin_sync_blocked: Vec::new(),
            last_renderer: None,
        }
    }
}

fn parse_settings_json(raw: &str) -> Option<Settings> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let has_ram_auto = val.get("ram_auto").and_then(|v| v.as_bool()).is_some();
    let mut s: Settings = serde_json::from_value(val).ok()?;
    if !has_ram_auto {
        s.ram_auto = migrate_ram_auto(s.ram_gb);
    }
    if !s.hw_accel_v2_migrated {
        s.hw_accel = true;
        s.hw_accel_v2_migrated = true;
    }
    Some(s)
}

static SETTINGS_CACHE: std::sync::OnceLock<std::sync::RwLock<Option<(PathBuf, Settings)>>> =
    std::sync::OnceLock::new();

fn settings_cache() -> &'static std::sync::RwLock<Option<(PathBuf, Settings)>> {
    SETTINGS_CACHE.get_or_init(|| std::sync::RwLock::new(None))
}

impl Settings {
    pub fn load() -> Settings {
        let path = root().join("settings.json");
        if let Ok(guard) = settings_cache().read() {
            if let Some((cached_path, cached)) = guard.as_ref() {
                if *cached_path == path {
                    return cached.clone();
                }
            }
        }
        let _g = STATE_LOCK.lock().ok();
        let loaded = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| parse_settings_json(&raw))
            .unwrap_or_default();
        if let Ok(mut guard) = settings_cache().write() {
            *guard = Some((path, loaded.clone()));
        }
        loaded
    }
    #[cfg(test)]
    pub fn save(&self) {
        let _g = STATE_LOCK.lock().ok();
        let path = root().join("settings.json");
        let mut clean = self.clone();
        if !clean.ram_gb.is_finite() {
            clean.ram_gb = 4.0;
        }
        clean.ram_gb = clean.ram_gb.clamp(1.0, max_ram_gb() as f64);
        let _ = write_json(&path, &clean);
        if let Ok(mut guard) = settings_cache().write() {
            *guard = Some((path, clean));
        }
    }
    pub fn update(f: impl FnOnce(&mut Settings)) -> Settings {
        let _g = STATE_LOCK.lock().ok();
        let path = root().join("settings.json");
        let mut s = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| parse_settings_json(&raw))
            .unwrap_or_default();
        f(&mut s);
        if !s.ram_gb.is_finite() {
            s.ram_gb = 4.0;
        }
        s.ram_gb = s.ram_gb.clamp(1.0, max_ram_gb() as f64);
        let _ = write_json(&path, &s);
        if let Ok(mut guard) = settings_cache().write() {
            *guard = Some((path, s.clone()));
        }
        s
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub uuid: String,
    pub kind: String,
}

pub fn load_accounts() -> Vec<Account> {
    let _g = STATE_LOCK.lock().ok();
    read_json(&root().join("accounts.json")).unwrap_or_default()
}
pub fn save_accounts(accs: &[Account]) {
    let _g = STATE_LOCK.lock().ok();
    let _ = write_json(&root().join("accounts.json"), &accs.to_vec());
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MsaTokenRecord {
    pub account_id: String,
    pub refresh_token: String,
    pub mc_access_token: String,
    #[serde(default)]
    pub xuid: String,
    pub expires_at: u64,
}

fn msa_tokens_path() -> PathBuf {
    root().join("msa_tokens.dat")
}

fn msa_key_path() -> PathBuf {
    root().join(".msa.key")
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn set_owner_only_perms(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
}

fn load_or_create_msa_key() -> Option<[u8; 32]> {
    let kp = msa_key_path();
    if let Ok(bytes) = std::fs::read(&kp) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Some(key);
        }
    }
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).ok()?;
    if let Some(p) = kp.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(&kp, &key).ok()?;
    set_owner_only_perms(&kp);
    Some(key)
}

fn sha256_keystream_xor(key: &[u8; 32], nonce: &[u8; 16], data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut out = Vec::with_capacity(data.len());
    let mut counter: u64 = 0;
    for chunk in data.chunks(32) {
        let mut h = Sha256::new();
        h.update(b"snowy-msa-ctr-v1");
        h.update(key);
        h.update(nonce);
        h.update(counter.to_le_bytes());
        let block = h.finalize();
        for (i, b) in chunk.iter().enumerate() {
            out.push(b ^ block[i]);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

fn msa_mac(key: &[u8; 32], nonce: &[u8; 16], ciphertext: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"snowy-msa-mac-v1");
    h.update(key);
    h.update(nonce);
    h.update((ciphertext.len() as u64).to_le_bytes());
    h.update(ciphertext);
    let mut tag = [0u8; 32];
    tag.copy_from_slice(&h.finalize());
    tag
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn read_msa_tokens_locked() -> Vec<MsaTokenRecord> {
    let path = msa_tokens_path();
    let Ok(raw) = std::fs::read(&path) else {
        return Vec::new();
    };
    if raw.len() < 16 + 32 {
        return Vec::new();
    }
    let Some(key) = load_or_create_msa_key() else {
        return Vec::new();
    };
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&raw[..16]);
    let ct_end = raw.len() - 32;
    let ciphertext = &raw[16..ct_end];
    let tag = &raw[ct_end..];
    let expected = msa_mac(&key, &nonce, ciphertext);
    if !ct_eq(tag, &expected) {
        return Vec::new();
    }
    let plain = sha256_keystream_xor(&key, &nonce, ciphertext);
    serde_json::from_slice(&plain).unwrap_or_default()
}

fn write_msa_tokens_locked(list: &[MsaTokenRecord]) {
    let Some(key) = load_or_create_msa_key() else {
        return;
    };
    let Ok(plain) = serde_json::to_vec(list) else {
        return;
    };
    let mut nonce = [0u8; 16];
    if getrandom::getrandom(&mut nonce).is_err() {
        return;
    }
    let ciphertext = sha256_keystream_xor(&key, &nonce, &plain);
    let tag = msa_mac(&key, &nonce, &ciphertext);
    let mut blob = Vec::with_capacity(16 + ciphertext.len() + 32);
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&ciphertext);
    blob.extend_from_slice(&tag);
    let path = msa_tokens_path();
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if std::fs::write(&path, &blob).is_ok() {
        set_owner_only_perms(&path);
    }
}

pub fn load_msa_token(account_id: &str) -> Option<MsaTokenRecord> {
    let _g = STATE_LOCK.lock().ok();
    read_msa_tokens_locked()
        .into_iter()
        .find(|t| t.account_id == account_id)
}

pub fn save_msa_token(record: &MsaTokenRecord) {
    let _g = STATE_LOCK.lock().ok();
    let mut list = read_msa_tokens_locked();
    list.retain(|t| t.account_id != record.account_id);
    list.push(record.clone());
    write_msa_tokens_locked(&list);
}

pub fn remove_msa_token(account_id: &str) {
    let _g = STATE_LOCK.lock().ok();
    let path = msa_tokens_path();
    if !path.exists() {
        return;
    }
    let mut list = read_msa_tokens_locked();
    let before = list.len();
    list.retain(|t| t.account_id != account_id);
    if list.len() != before {
        write_msa_tokens_locked(&list);
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub version_id: String,
    pub loader: String,
}

pub fn load_profiles() -> Vec<Profile> {
    let _g = STATE_LOCK.lock().ok();
    read_json(&root().join("profiles.json")).unwrap_or_default()
}
pub fn save_profiles(profiles: &[Profile]) {
    let _g = STATE_LOCK.lock().ok();
    let _ = write_json(&root().join("profiles.json"), &profiles.to_vec());
}

pub fn mods_dir() -> PathBuf {
    active_game_dir().join("mods")
}
pub fn shaders_dir() -> PathBuf {
    active_game_dir().join("shaderpacks")
}
pub fn content_dir_for(ptype: &str) -> PathBuf {
    match ptype {
        "resourcepack" => active_game_dir().join("resourcepacks"),
        "shaderpack" => shaders_dir(),
        _ => mods_dir(),
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct InstalledMeta {
    pub title: String,
    pub icon_url: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub mc_version: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mod_id: String,
    #[serde(default)]
    pub loader: String,
    #[serde(default)]
    pub depends: Vec<String>,
}

pub type MetaMap = BTreeMap<String, InstalledMeta>;

fn meta_path() -> PathBuf {
    root().join("cache").join("installed_meta.json")
}
pub fn load_meta() -> MetaMap {
    let _g = META_LOCK.lock().ok();
    read_json(&meta_path()).unwrap_or_default()
}
pub fn update_meta<R>(f: impl FnOnce(&mut MetaMap) -> R) -> R {
    let _g = META_LOCK.lock().ok();
    let path = meta_path();
    let mut map: MetaMap = read_json(&path).unwrap_or_default();
    let out = f(&mut map);
    let _ = write_json(&path, &map);
    out
}
pub fn meta_key(ptype: &str, filename: &str) -> String {
    format!("{ptype}/{filename}")
}

pub fn record_installed_meta(ptype: &str, filename: &str, meta: &InstalledMeta) {
    update_meta(|map| {
        map.insert(meta_key(ptype, filename), meta.clone());
    });
}
pub fn get_installed_meta(ptype: &str, filename: &str) -> Option<InstalledMeta> {
    load_meta().get(&meta_key(ptype, filename)).cloned()
}

/// Migration: remove legacy `shader/` meta namespace (now `shaderpack/`).
pub fn cleanup_legacy_meta() {
    let _g = META_LOCK.lock().ok();
    let path = meta_path();
    let mut map: MetaMap = read_json(&path).unwrap_or_default();
    let before = map.len();
    map.retain(|k, _| !k.starts_with("shader/"));
    if map.len() != before {
        let _ = write_json(&path, &map);
    }
}

pub fn remove_installed_meta(ptype: &str, filename: &str) {
    let _g = META_LOCK.lock().ok();
    let path = meta_path();
    let mut map: MetaMap = read_json(&path).unwrap_or_default();
    if map.remove(&meta_key(ptype, filename)).is_some() {
        let _ = write_json(&path, &map);
    }
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

pub fn next_seq() -> u64 {
    TMP_SEQ.fetch_add(1, Ordering::Relaxed)
}

pub fn read_file_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not inspect file: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err("Refusing to read symbolic link".into());
    }
    if !meta.is_file() {
        return Err("Target path is not a regular file".into());
    }
    if meta.len() > max_bytes as u64 {
        return Err(format!("File exceeds {} MB limit", max_bytes / (1024 * 1024)));
    }
    let f = fs::File::open(path).map_err(|e| format!("Could not open file: {e}"))?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(max_bytes));
    f.take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read file: {e}"))?;
    if buf.len() > max_bytes {
        return Err(format!("File exceeds {} MB limit", max_bytes / (1024 * 1024)));
    }
    Ok(buf)
}

fn write_bytes_atomic_inner(path: &Path, data: &[u8], private_mode: bool) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err("Refusing to overwrite symlink".into());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = next_seq();
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "state".into());
    let tmp = path.with_file_name(format!(".{file_name}.tmp-{}-{nanos}-{seq}", std::process::id()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private_mode;
    let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
    if let Err(e) = f.write_all(data).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    drop(f);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

pub fn write_bytes_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    write_bytes_atomic_inner(path, data, false)
}

pub fn write_bytes_atomic_private(path: &Path, data: &[u8]) -> Result<(), String> {
    write_bytes_atomic_inner(path, data, true)
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_bytes_atomic(path, &data)
}

pub fn write_json_private<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_bytes_atomic_private(path, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_profile_dir_name_sanitizes_traversal() {
        assert_eq!(safe_profile_dir_name("fabric-1.21.4"), "fabric-1.21.4");
        assert_eq!(safe_profile_dir_name("../evil/path"), ".._evil_path");
        assert_eq!(safe_profile_dir_name(".."), "default");
        assert_eq!(safe_profile_dir_name(""), "default");
    }

    #[test]
    fn max_ram_gb_is_bounded() {
        let m = max_ram_gb();
        assert!((1..=32).contains(&m));
    }

    #[test]
    fn max_ram_no_longer_forces_four_gb_floor() {
        assert_eq!(clamp_max_ram(2), 1);
        assert_eq!(clamp_max_ram(4), 3);
        assert_eq!(clamp_max_ram(16), 12);
        assert_eq!(clamp_max_ram(64), 32);
    }

    #[test]
    fn ram_auto_migration_treats_exactly_four_as_untouched() {
        assert!(migrate_ram_auto(4.0));
        assert!(!migrate_ram_auto(2.0));
        assert!(!migrate_ram_auto(6.0));
    }

    #[test]
    fn legacy_json_without_ram_auto_preserves_deliberate_ram() {
        let s_four = parse_settings_json(r#"{"ram_gb": 4.0}"#).unwrap();
        assert!(s_four.ram_auto);
        let s_six = parse_settings_json(r#"{"ram_gb": 6.0}"#).unwrap();
        assert!(!s_six.ram_auto);
        let s_explicit = parse_settings_json(r#"{"ram_gb": 4.0, "ram_auto": false}"#).unwrap();
        assert!(!s_explicit.ram_auto);
    }

    #[test]
    fn clamp_max_ram_handles_overflow_and_1gb_hosts() {
        assert_eq!(clamp_max_ram(u32::MAX), 32);
        assert_eq!(clamp_max_ram(1), 1);
        assert_eq!(bytes_to_ram_gb(1024 * 1024 * 1024), Some(1));
        assert_eq!(bytes_to_ram_gb(0), None);
    }

    #[test]
    fn isolated_profile_uses_instances_subdir() {
        let mut s = Settings::default();
        assert_eq!(game_dir_for_profile("fabric-1.21.4", &s), game_dir());
        s.isolate_profiles = true;
        let isolated = game_dir_for_profile("fabric-1.21.4", &s);
        assert!(isolated.ends_with("instances/fabric-1.21.4") || isolated.ends_with("instances\\fabric-1.21.4"));
    }
}
