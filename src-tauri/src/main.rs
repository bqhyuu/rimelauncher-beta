#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod auth;
mod bridge;
mod catalog;
mod crash;
mod discord;
mod java;
mod launch;
mod loaders;
mod mc_options;
mod mods;
mod mojang;
mod perf;
mod servers;
mod skin_sync;
mod skins;
mod store;
mod wallpapers;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use store::{Account, Profile, Settings};
use tauri::{Emitter, LogicalSize, Manager};

const SETUP_WIN_W: f64 = 540.0;
const SETUP_WIN_H: f64 = 348.0;
const MAIN_WIN_W: f64 = 1180.0;
const MAIN_WIN_H: f64 = 670.0;
const MAIN_MIN_W: f64 = 980.0;
const MAIN_MIN_H: f64 = 600.0;

fn apply_window_mode(win: &tauri::WebviewWindow, compact: bool) {
    if compact {
        let _ = win.unmaximize();
        let _ = win.set_min_size(Some(LogicalSize::new(SETUP_WIN_W, SETUP_WIN_H)));
        let _ = win.set_size(LogicalSize::new(SETUP_WIN_W, SETUP_WIN_H));
        let _ = win.set_resizable(false);
        let _ = win.center();
    } else {
        let _ = win.set_resizable(true);
        let _ = win.set_min_size(Some(LogicalSize::new(MAIN_MIN_W, MAIN_MIN_H)));
        let _ = win.set_size(LogicalSize::new(MAIN_WIN_W, MAIN_WIN_H));
        let _ = win.center();
    }
}

#[tauri::command]
fn set_setup_window_mode(app: tauri::AppHandle, compact: bool) {
    if let Some(win) = app.get_webview_window("main") {
        apply_window_mode(&win, compact);
    }
}

static MC_RUNNING_CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
static INSTALL_BUSY: AtomicBool = AtomicBool::new(false);
static LAUNCH_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) struct FlagGuard(&'static AtomicBool);
impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn acquire_flag(flag: &'static AtomicBool, msg: &str) -> Result<FlagGuard, String> {
    flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .map(|_| FlagGuard(flag))
        .map_err(|_| msg.to_string())
}

pub(crate) fn set_minecraft_running(value: bool) {
    if let Ok(mut cache) = MC_RUNNING_CACHE.lock() {
        *cache = Some((Instant::now(), value));
    }
}

fn active_profile() -> Result<Profile, String> {
    let settings = Settings::load();
    let profiles = store::load_profiles();
    settings
        .active_profile
        .as_ref()
        .and_then(|id| profiles.iter().find(|p| &p.id == id).cloned())
        .or_else(|| profiles.first().cloned())
        .ok_or_else(|| "No profile yet - install a version first".into())
}

#[tauri::command]
fn get_system_info() -> serde_json::Value {
    let gd = store::active_game_dir();
    let dd = store::root();
    serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "version": env!("CARGO_PKG_VERSION"),
        "total_ram_gb": store::system_memory_gb(),
        "max_ram_gb": store::max_ram_gb(),
        "game_dir": gd.to_string_lossy(),
        "game_dir_display": store::display_path(&gd),
        "data_dir_display": store::display_path(&dd),
    })
}

fn dir_writable(path: &std::path::Path) -> bool {
    use std::io::Write as _;
    if std::fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(format!(
        ".rime-probe-{}-{}",
        std::process::id(),
        store::next_seq()
    ));
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut f| f.write_all(b"ok"))
        .is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[tauri::command]
fn check_environment() -> serde_json::Value {
    let total = store::system_memory_gb();
    let max = store::max_ram_gb();
    let recommended = (perf::recommended_heap_mb(total) / 1024).max(1).min(max);
    let data_ok = dir_writable(&store::root());
    let game_ok = dir_writable(&store::active_game_dir());
    let java21_ready = java::find_java_in_dir(&java::temurin_dir(21), 0).is_some();
    let java17_ready = java::find_java_in_dir(&java::temurin_dir(17), 0).is_some();
    let has_account = !store::load_accounts().is_empty();
    serde_json::json!({
        "data_dir_ok": data_ok,
        "game_dir_ok": game_ok,
        "java21_ready": java21_ready,
        "java17_ready": java17_ready,
        "total_ram_gb": total,
        "max_ram_gb": max,
        "recommended_ram_gb": recommended,
        "has_account": has_account,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    })
}

#[tauri::command]
async fn install_essential_java(app: tauri::AppHandle, major: u32) -> Result<String, String> {
    if !matches!(major, 8 | 17 | 21 | 25) {
        return Err("Only Temurin Java 8, 17, 21, or 25 is supported".into());
    }
    let guard = acquire_flag(&INSTALL_BUSY, "Another installation is already in progress")?;
    let res = java::ensure_java(&app, major).await;
    drop(guard);
    store::emit_progress(&app, "done", 1, 1, "Ready");
    res.map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
async fn list_versions() -> Result<Vec<serde_json::Value>, String> {
    let manifest = mojang::fetch_manifest().await?;
    let installed = mojang::installed_versions();
    Ok(manifest
        .versions
        .iter()
        .map(|v| {
            serde_json::json!({
                "id": v.id,
                "type": v.kind,
                "releaseTime": v.release_time,
                "installed": installed.contains(&v.id)
            })
        })
        .collect())
}

#[tauri::command]
async fn install_version(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let guard = acquire_flag(&INSTALL_BUSY, "Another installation is already in progress")?;
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        match mojang::ensure_version_installed(&app, &id).await {
            Ok(()) => {
                let pid = format!("vanilla-{id}");
                let mut profiles = store::load_profiles();
                if !profiles.iter().any(|p| p.id == pid) {
                    profiles.push(Profile {
                        id: pid.clone(),
                        name: format!("Vanilla {id}"),
                        mc_version: id.clone(),
                        version_id: id.clone(),
                        loader: "vanilla".into(),
                    });
                    store::save_profiles(&profiles);
                }
                store::Settings::update(|s| {
                    s.active_profile = Some(pid);
                });
                store::ensure_dirs();
                let _ = app.emit("version-installed", id.clone());
            }
            Err(e) => {
                let _ = app.emit("install-error", e.clone());
            }
        }
    });
    Ok(())
}

#[tauri::command]
async fn list_loader_versions(mc: String, loader: String) -> Result<Vec<loaders::LoaderVersion>, String> {
    loaders::list_loader_versions(&mc, &loader).await
}

/// `version`: a build from list_loader_versions, or none for the newest.
#[tauri::command]
async fn install_loader(app: tauri::AppHandle, mc: String, loader: String, version: Option<String>) -> Result<(), String> {
    let guard = acquire_flag(&INSTALL_BUSY, "Another installation is already in progress")?;
    if let Some(v) = version.as_deref() {
        mojang::validate_single_segment(v)?;
    }
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let res = match loaders::install_loader(&app, &mc, &loader, version.as_deref()).await {
            Ok(vid) => {
                let pid = format!("{loader}-{mc}");
                let name = match loader.as_str() {
                    "fabric" => format!("Fabric {mc}"),
                    "quilt" => format!("Quilt {mc}"),
                    "forge" => format!("Forge {mc}"),
                    "neoforge" => format!("NeoForge {mc}"),
                    _ => format!("{loader} {mc}"),
                };
                let mut profiles = store::load_profiles();
                profiles.retain(|p| p.id != pid);
                profiles.push(Profile {
                    id: pid.clone(),
                    name: name.clone(),
                    mc_version: mc.clone(),
                    version_id: vid,
                    loader: loader.clone(),
                });
                store::save_profiles(&profiles);
                store::Settings::update(|s| {
                    s.active_profile = Some(pid.clone());
                });
                store::ensure_dirs();
                Ok(pid)
            }
            Err(e) => Err(e),
        };
        let _ = app.emit(
            "loader-installed",
            serde_json::json!({ "loader": loader, "mc": mc, "result": res }),
        );
    });
    Ok(())
}

#[tauri::command]
fn list_profiles() -> Vec<Profile> {
    store::load_profiles()
}

#[tauri::command]
fn set_active_profile(id: String) {
    store::Settings::update(|s| {
        s.active_profile = Some(id);
    });
    store::ensure_dirs();
}

fn dir_size_bytes(path: &std::path::Path, depth: u8) -> u64 {
    if depth > 12 {
        return 0;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            total = total.saturating_add(dir_size_bytes(&e.path(), depth + 1));
        }
    }
    total
}

#[tauri::command]
fn delete_profile(id: String, delete_files: Option<bool>) -> Result<serde_json::Value, String> {
    if delete_files.unwrap_or(false) && minecraft_running() {
        return Err("Close Minecraft before uninstalling version files".into());
    }
    let mut profiles = store::load_profiles();
    let Some(pos) = profiles.iter().position(|p| p.id == id) else {
        return Err("Profile not found".into());
    };
    let removed = profiles.remove(pos);
    store::save_profiles(&profiles);

    let next_active = profiles.first().map(|p| p.id.clone());
    store::Settings::update(|s| {
        if s.active_profile.as_deref() == Some(id.as_str()) {
            s.active_profile = next_active;
        }
    });

    let mut freed_bytes = 0u64;
    if delete_files.unwrap_or(false) {
        let vid_still_used = profiles.iter().any(|p| p.version_id == removed.version_id);
        if !vid_still_used && mojang::validate_single_segment(&removed.version_id).is_ok() {
            let vdir = store::root().join("versions").join(&removed.version_id);
            freed_bytes = freed_bytes.saturating_add(dir_size_bytes(&vdir, 0));
            let _ = std::fs::remove_dir_all(vdir);
        }
        let mc_still_used = profiles
            .iter()
            .any(|p| p.mc_version == removed.mc_version || p.version_id == removed.mc_version);
        if !mc_still_used && mojang::validate_single_segment(&removed.mc_version).is_ok() {
            let mcdir = store::root().join("versions").join(&removed.mc_version);
            freed_bytes = freed_bytes.saturating_add(dir_size_bytes(&mcdir, 0));
            let _ = std::fs::remove_dir_all(mcdir);
        }
        let inst = store::root()
            .join("instances")
            .join(store::safe_profile_dir_name(&removed.id));
        if inst.exists() {
            freed_bytes = freed_bytes.saturating_add(dir_size_bytes(&inst, 0));
            let _ = std::fs::remove_dir_all(inst);
        }
    }
    Ok(serde_json::json!({
        "removed": removed.id,
        "name": removed.name,
        "freed_bytes": freed_bytes
    }))
}

#[tauri::command]
fn uninstall_version(mc: String) -> Result<serde_json::Value, String> {
    mojang::validate_single_segment(&mc)?;
    if minecraft_running() {
        return Err("Close Minecraft before uninstalling a version".into());
    }
    let _guard = acquire_flag(&INSTALL_BUSY, "Wait for the current installation to finish")?;

    let mut profiles = store::load_profiles();
    let mut removed_profiles = Vec::new();
    profiles.retain(|p| {
        if p.mc_version == mc || p.version_id == mc {
            removed_profiles.push(p.clone());
            false
        } else {
            true
        }
    });
    store::save_profiles(&profiles);

    let next_active = profiles.first().map(|p| p.id.clone());
    store::Settings::update(|s| {
        if let Some(cur) = s.active_profile.as_deref() {
            if !profiles.iter().any(|p| p.id == cur) {
                s.active_profile = next_active;
            }
        }
    });

    let mut dirs_to_remove: std::collections::BTreeSet<std::path::PathBuf> =
        std::collections::BTreeSet::new();
    let versions_root = store::root().join("versions");
    dirs_to_remove.insert(versions_root.join(&mc));

    for p in &removed_profiles {
        if !profiles.iter().any(|rem| rem.version_id == p.version_id)
            && mojang::validate_single_segment(&p.version_id).is_ok()
        {
            dirs_to_remove.insert(versions_root.join(&p.version_id));
        }
        let inst = store::root()
            .join("instances")
            .join(store::safe_profile_dir_name(&p.id));
        if inst.exists() {
            dirs_to_remove.insert(inst);
        }
    }

    if let Ok(rd) = std::fs::read_dir(&versions_root) {
        for e in rd.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let dir_name = e.file_name().to_string_lossy().to_string();
            if profiles.iter().any(|p| p.version_id == dir_name) {
                continue;
            }
            let vj_path = e.path().join(format!("{dir_name}.json"));
            if let Some(vj) = store::read_json::<mojang::VersionJson>(&vj_path) {
                if vj.inherits_from.as_deref() == Some(mc.as_str()) {
                    dirs_to_remove.insert(e.path());
                }
            }
        }
    }

    let mut freed_bytes = 0u64;
    for dir in dirs_to_remove {
        if dir.exists() {
            freed_bytes = freed_bytes.saturating_add(dir_size_bytes(&dir, 0));
            std::fs::remove_dir_all(&dir).map_err(|e| format!("Failed to remove {}: {e}", dir.display()))?;
        }
    }

    Ok(serde_json::json!({
        "mc": mc,
        "removed_profiles": removed_profiles.len(),
        "freed_bytes": freed_bytes
    }))
}

#[tauri::command]
async fn launch_active(app: tauri::AppHandle) -> Result<(), String> {
    if minecraft_running() {
        return Err("Minecraft is already running".into());
    }
    let launch_guard = acquire_flag(&LAUNCH_BUSY, "Minecraft is already starting")?;
    let install_guard = acquire_flag(&INSTALL_BUSY, "Wait for the current installation to finish")?;
    let profile = active_profile()?;
    tauri::async_runtime::spawn(async move {
        let _launch_guard = launch_guard;
        if let Err(e) = launch::launch_profile(app.clone(), profile, None, install_guard).await {
            let _ = app.emit("install-error", e);
        }
    });
    Ok(())
}

/// Launch the active profile and connect straight into a server.
#[tauri::command]
async fn launch_server(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if minecraft_running() {
        return Err("Minecraft is already running".into());
    }
    let launch_guard = acquire_flag(&LAUNCH_BUSY, "Minecraft is already starting")?;
    let install_guard = acquire_flag(&INSTALL_BUSY, "Wait for the current installation to finish")?;
    let profile = active_profile()?;
    let list = servers::load_servers();
    let entry = list
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Server not found".to_string())?;
    /* Pass the user's original address - Minecraft handles SRV records natively. */
    let target = launch::LaunchTarget::Server(entry.address.clone(), entry.port);
    servers::mark_server_played(&id);
    tauri::async_runtime::spawn(async move {
        let _launch_guard = launch_guard;
        if let Err(e) = launch::launch_profile(app.clone(), profile, Some(target), install_guard).await {
            let _ = app.emit("install-error", e);
        }
    });
    Ok(())
}

#[tauri::command]
fn get_settings() -> Settings {
    Settings::load()
}

#[tauri::command]
fn win_gpu_pref_apply(javaw_path: Option<String>) -> Result<(), String> {
    perf::win_gpu_pref_apply(javaw_path.as_deref().unwrap_or(""))
}

#[tauri::command]
fn win_gpu_pref_reset() -> Result<(), String> {
    perf::win_gpu_pref_reset()
}

pub(crate) fn ensure_game_stopped_for_options(running: bool) -> Result<(), String> {
    if running {
        Err("Close Minecraft before changing graphics or options.txt settings".into())
    } else {
        Ok(())
    }
}

#[tauri::command]
fn set_ultra_performance(enable: bool) -> Result<mc_options::McOptions, String> {
    ensure_game_stopped_for_options(minecraft_running())?;
    if enable {
        let current = mc_options::get_mc_options();
        let next = perf::ultra_options(&current);
        let applied = mc_options::write_options_at(&mc_options::options_path(), &next)?;
        store::Settings::update(|s| {
            if !s.perf_ultra || s.perf_ultra_backup.is_none() {
                s.perf_ultra_backup = Some(current);
            }
            s.perf_ultra = true;
        });
        Ok(applied)
    } else {
        let current = mc_options::get_mc_options();
        let backup = Settings::load().perf_ultra_backup;
        let restored = perf::ultra_revert_from(&current, backup, perf::probe().tier);
        let applied = mc_options::write_options_at(&mc_options::options_path(), &restored)?;
        store::Settings::update(|s| {
            s.perf_ultra = false;
            s.perf_ultra_backup = None;
        });
        Ok(applied)
    }
}

#[tauri::command]
fn set_settings(new_settings: Settings) {
    let saved = store::Settings::update(|s| {
        s.ram_gb = new_settings.ram_gb;
        s.ram_auto = new_settings.ram_auto;
        s.jvm_args = new_settings.jvm_args.clone();
        s.java_path = new_settings.java_path.clone();
        s.isolate_profiles = new_settings.isolate_profiles;
        s.setup_done = new_settings.setup_done;
        s.resolution = new_settings.resolution;
        s.fullscreen = new_settings.fullscreen;
        s.discord_rpc = new_settings.discord_rpc;
        s.perf_jvm = new_settings.perf_jvm;
        s.perf_gpu_env = new_settings.perf_gpu_env;
        s.perf_priority = new_settings.perf_priority;
        s.perf_mc_options = new_settings.perf_mc_options;
        s.perf_mc_options_applied = new_settings.perf_mc_options_applied;
        s.perf_win_gpu_pref = new_settings.perf_win_gpu_pref;
        s.perf_ultra = new_settings.perf_ultra;
        if new_settings.perf_ultra_backup.is_some() || !new_settings.perf_ultra {
            s.perf_ultra_backup = new_settings.perf_ultra_backup.clone();
        }
        s.hw_accel = new_settings.hw_accel;
        s.hw_accel_v2_migrated = true;
        if !new_settings.perf_gc_mode.trim().is_empty() {
            s.perf_gc_mode = new_settings.perf_gc_mode.clone();
        }
        if new_settings.perf_gc_pause_ms > 0 {
            s.perf_gc_pause_ms = new_settings.perf_gc_pause_ms.clamp(20, 200);
        }
        if !new_settings.perf_xms_mode.trim().is_empty() {
            s.perf_xms_mode = new_settings.perf_xms_mode.clone();
        }
        s.perf_str_dedup = new_settings.perf_str_dedup;
        s.perf_compact_headers = new_settings.perf_compact_headers;
        if new_settings.perf_shader_cache_gb > 0 {
            s.perf_shader_cache_gb = new_settings.perf_shader_cache_gb.clamp(1, 16);
        }
        s.perf_glthread = new_settings.perf_glthread;
        if !new_settings.perf_prime_mode.trim().is_empty() {
            s.perf_prime_mode = new_settings.perf_prime_mode.clone();
        }
        if !new_settings.perf_on_launch.trim().is_empty() {
            s.perf_on_launch = new_settings.perf_on_launch.clone();
        }
        s.bridge_enabled = new_settings.bridge_enabled;
        s.bridge_telemetry = new_settings.bridge_telemetry;
        if new_settings.bridge_interval_ms > 0 {
            s.bridge_interval_ms = new_settings.bridge_interval_ms.clamp(500, 2000);
        }
        s.bridge_ingame_ui = new_settings.bridge_ingame_ui;
        s.bridge_hot_skin = new_settings.bridge_hot_skin;
        s.bridge_hd_skins = new_settings.bridge_hd_skins;
        s.bridge_auto_gc = new_settings.bridge_auto_gc;
        s.skin_p2p_sync = new_settings.skin_p2p_sync;
        if !new_settings.skin_sync_blocked.is_empty() || !s.skin_sync_blocked.is_empty() {
            s.skin_sync_blocked = new_settings
                .skin_sync_blocked
                .iter()
                .filter_map(|n| auth::validate_player_name(n).ok())
                .map(|n| n.to_ascii_lowercase())
                .take(256)
                .collect();
        }
        let trimmed_discord_id = new_settings.discord_app_id.trim();
        if trimmed_discord_id.is_empty() || discord::validate_app_id(trimmed_discord_id).is_some() {
            s.discord_app_id = trimmed_discord_id.to_string();
        }
        if !new_settings.language.trim().is_empty() {
            s.language = new_settings.language.clone();
        }
        if new_settings.active_profile.is_some() {
            s.active_profile = new_settings.active_profile.clone();
        }
        if new_settings.active_account.is_some() {
            s.active_account = new_settings.active_account.clone();
        }
    });
    store::ensure_dirs();
    discord::sync_settings(saved);
}

// game logs

#[tauri::command]
async fn read_game_log(
    profile_id: Option<String>,
    max_lines: Option<usize>,
) -> Result<serde_json::Value, String> {
    let pid = match profile_id.filter(|s| !s.trim().is_empty()) {
        Some(p) => p,
        None => active_profile()?.id,
    };
    tauri::async_runtime::spawn_blocking(move || {
        const MAX_LOG_TAIL_BYTES: u64 = 2 * 1024 * 1024;
        use std::io::{Read, Seek, SeekFrom};
        let path = store::root()
            .join("logs")
            .join(format!("game-{}.log", store::safe_profile_dir_name(&pid)));
        if !path.is_file() {
            return Ok(serde_json::json!({
                "exists": false,
                "path": path.to_string_lossy(),
                "display_path": store::display_path(&path),
                "content": ""
            }));
        }
        let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if file_len > MAX_LOG_TAIL_BYTES {
            let _ = f.seek(SeekFrom::Start(file_len - MAX_LOG_TAIL_BYTES));
        }
        let mut buf = Vec::with_capacity((file_len.min(MAX_LOG_TAIL_BYTES)) as usize);
        f.take(MAX_LOG_TAIL_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        let raw = String::from_utf8_lossy(&buf);
        let limit = max_lines.unwrap_or(400).clamp(20, 2000);
        let all_lines: Vec<&str> = raw.lines().collect();
        let lines = if file_len > MAX_LOG_TAIL_BYTES && all_lines.len() > 1 {
            &all_lines[1..]
        } else {
            &all_lines[..]
        };
        let error_count = lines
            .iter()
            .filter(|l| {
                l.contains("/ERROR]")
                    || l.contains("/FATAL]")
                    || l.contains("Exception")
                    || l.contains("Error:")
            })
            .count();
        let warn_count = lines.iter().filter(|l| l.contains("/WARN]")).count();
        let diag = crash::diagnose(&raw, &Settings::load().language);
        let start = lines.len().saturating_sub(limit);
        let tail = lines[start..].join("\n");
        Ok(serde_json::json!({
            "exists": true,
            "path": path.to_string_lossy(),
            "display_path": store::display_path(&path),
            "total_lines": lines.len(),
            "error_count": error_count,
            "warn_count": warn_count,
            "diagnosis": diag,
            "content": tail
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_log_file(path: String) -> Result<(), String> {
    let logs_root = store::root().join("logs");
    let target = std::path::PathBuf::from(&path);
    let canon_root = std::fs::canonicalize(&logs_root).map_err(|e| e.to_string())?;
    let canon_target = std::fs::canonicalize(&target).map_err(|e| e.to_string())?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to open path outside logs directory".into());
    }
    if canon_target.extension().and_then(|s| s.to_str()) != Some("log") {
        return Err("Only .log files may be opened here".into());
    }
    #[cfg(windows)]
    {
        let s = canon_target.to_string_lossy();
        let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
        return open_target(std::ffi::OsStr::new(clean));
    }
    #[cfg(not(windows))]
    open_target(canon_target.as_os_str())
}

#[tauri::command]
async fn pick_java_file() -> Result<Option<String>, String> {
    #[allow(unused_mut)]
    let mut dialog = rfd::AsyncFileDialog::new().set_title("Select Java executable");
    #[cfg(windows)]
    {
        dialog = dialog.add_filter("Java executable", &["exe"]);
    }
    Ok(dialog
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().to_string()))
}

// installed content metadata

#[tauri::command]
async fn list_mods_meta(
    ptype: String,
) -> std::collections::BTreeMap<String, store::InstalledMeta> {
    mods::backfill_meta(&ptype).await
}

#[tauri::command]
async fn rescan_mods_meta(ptype: String) -> usize {
    mods::rescan_meta(&ptype).await
}

#[tauri::command]
fn dedupe_mods(ptype: String) -> usize {
    mods::dedupe_versions(&ptype)
}

#[tauri::command]
fn missing_mod_depends(ptype: String) -> std::collections::BTreeMap<String, Vec<String>> {
    mods::missing_depends(&ptype)
}

#[cfg(target_os = "linux")]
fn proc_start_ticks(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    after_comm.split_whitespace().nth(19)?.parse::<u64>().ok()
}

/* Spawned game PIDs (+ start time ticks on Linux to prevent PID-reuse kills). */
static GAME_PIDS: Mutex<Vec<(u32, Option<u64>)>> = Mutex::new(Vec::new());

pub(crate) fn track_pid(pid: u32) {
    #[cfg(target_os = "linux")]
    let start = proc_start_ticks(pid);
    #[cfg(not(target_os = "linux"))]
    let start: Option<u64> = None;
    if let Ok(mut v) = GAME_PIDS.lock() {
        v.retain(|(p, _)| *p != pid);
        v.push((pid, start));
    }
}

pub(crate) fn untrack_pid(pid: u32) {
    if let Ok(mut v) = GAME_PIDS.lock() {
        v.retain(|(p, _)| *p != pid);
    }
}

#[cfg(not(target_os = "linux"))]
fn game_pids() -> Vec<u32> {
    GAME_PIDS
        .lock()
        .map(|v| v.iter().map(|(p, _)| *p).collect())
        .unwrap_or_default()
}

/* Send stop signal to a process (including child tree on Windows). */
fn terminate_pid(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .arg("-15")
            .arg(pid.to_string())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

fn open_target(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let is_url = target.to_string_lossy().starts_with("http");
        let mut cmd = if is_url {
            let mut c = std::process::Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        } else {
            std::process::Command::new("explorer")
        };
        return cmd.arg(target).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(target_os = "macos")]
    {
        return std::process::Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let clean_linux_env = |cmd: &mut std::process::Command| {
            if std::env::var_os("APPIMAGE").is_some() {
                cmd.env_remove("LD_LIBRARY_PATH")
                    .env_remove("APPDIR")
                    .env_remove("APPIMAGE")
                    .env_remove("GDK_PIXBUF_MODULE_FILE")
                    .env_remove("GDK_PIXBUF_MODULEDIR")
                    .env_remove("GIO_MODULE_DIR")
                    .env_remove("GSETTINGS_SCHEMA_DIR");
            }
        };
        let mut xdg = std::process::Command::new("xdg-open");
        clean_linux_env(&mut xdg);
        if xdg.arg(target).spawn().is_ok() {
            return Ok(());
        }
        let mut gio = std::process::Command::new("gio");
        clean_linux_env(&mut gio);
        gio.arg("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "linux")]
fn game_pids() -> Vec<u32> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let self_pid = std::process::id();
    let my_uid = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    let mut out = Vec::new();

    if let Ok(tracked) = GAME_PIDS.lock() {
        for &(pid, expected_start) in tracked.iter() {
            if pid != self_pid {
                if let Some(cur_start) = proc_start_ticks(pid) {
                    if expected_start.is_none_or(|exp| exp == cur_start) {
                        out.push(pid);
                    }
                }
            }
        }
    }
    if !out.is_empty() {
        return out;
    }

    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        if let Some(uid) = my_uid {
            let Ok(meta) = std::fs::metadata(format!("/proc/{pid}")) else {
                continue;
            };
            if meta.uid() != uid {
                continue;
            }
        }
        let Ok(f) = std::fs::File::open(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let mut buf = Vec::new();
        if f.take(64 * 1024).read_to_end(&mut buf).is_err() || buf.is_empty() {
            continue;
        }
        let argv0_end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let argv0 = String::from_utf8_lossy(&buf[..argv0_end]);
        let exe_name = argv0.rsplit('/').next().unwrap_or(&argv0);
        if !exe_name.starts_with("java") {
            continue;
        }
        let cmd = buf
            .iter()
            .map(|&b| if b == 0 { b' ' } else { b })
            .collect::<Vec<u8>>();
        let cmd = String::from_utf8_lossy(&cmd);
        let ours = cmd.contains(".rimelauncher");
        let mc = cmd.contains("net.minecraft")
            || cmd.contains("cpw.mods.bootstraplauncher")
            || cmd.contains("net.fabricmc.loader")
            || cmd.contains("org.quiltmc.loader");
        if ours && mc && !out.contains(&pid) {
            out.push(pid);
        }
    }
    out
}

#[tauri::command]
fn minecraft_running() -> bool {
    if let Ok(cache) = MC_RUNNING_CACHE.lock() {
        if let Some((at, value)) = *cache {
            if at.elapsed() < Duration::from_secs(3) {
                return value;
            }
        }
    }
    let value = !game_pids().is_empty();
    if let Ok(mut cache) = MC_RUNNING_CACHE.lock() {
        *cache = Some((Instant::now(), value));
    }
    value
}

#[tauri::command]
fn stop_game(app: tauri::AppHandle) -> Result<bool, String> {
    let pids = game_pids();
    if pids.is_empty() {
        return Ok(false);
    }
    let mut failed = 0;
    for pid in &pids {
        if !terminate_pid(*pid) {
            failed += 1;
        }
    }
    crate::set_minecraft_running(false);
    discord::set_idle();
    let _ = app.emit("launch-exit", serde_json::json!({ "profile": "" }));
    if failed > 0 {
        return Err(format!("Could not send a stop signal to {failed} process(es)"));
    }
    Ok(true)
}

#[tauri::command]
fn list_mods(ptype: String) -> Vec<serde_json::Value> {
    mods::list(&ptype)
        .into_iter()
        .map(|name| {
            let path = mods::dir_for(&ptype).join(&name);
            let meta = std::fs::metadata(&path).ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified = meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            serde_json::json!({
                "name": name,
                "size": size,
                "modified": modified,
                "enabled": !mods::is_disabled(&name)
            })
        })
        .collect()
}

#[tauri::command]
fn toggle_mod(ptype: String, filename: String) -> Result<String, String> {
    mods::toggle(&ptype, &filename)
}

#[tauri::command]
fn toggle_all_mods(ptype: String, enable: bool) -> (u32, u32) {
    mods::toggle_all(&ptype, enable)
}

#[tauri::command]
fn delete_mod(ptype: String, filename: String) -> Result<mods::TrashEntry, String> {
    mods::delete(&ptype, &filename)
}

#[tauri::command]
fn undo_delete_mod(ptype: String, id: String) -> Result<String, String> {
    mods::restore_delete(&ptype, &id)
}

static MS_LOGIN_CANCEL: AtomicBool = AtomicBool::new(false);
static MS_LOGIN_BUSY: AtomicBool = AtomicBool::new(false);

#[tauri::command]
async fn begin_ms_login() -> Result<auth::DeviceCodePrompt, String> {
    MS_LOGIN_CANCEL.store(false, Ordering::Relaxed);
    auth::begin_ms_device_flow().await
}

#[tauri::command]
async fn poll_ms_login(
    device_code: String,
    interval: u64,
    expires_in: u64,
) -> Result<Account, String> {
    let _guard = acquire_flag(&MS_LOGIN_BUSY, "Microsoft sign-in is already in progress")?;
    auth::poll_ms_device_flow(&device_code, interval, expires_in, &MS_LOGIN_CANCEL).await
}

#[tauri::command]
fn cancel_ms_login() {
    MS_LOGIN_CANCEL.store(true, Ordering::Relaxed);
}

#[tauri::command]
fn login_offline(name: String) -> Result<Account, String> {
    let clean = auth::validate_player_name(&name)?;
    let acc = auth::offline_account(&clean);
    auth::save_account(&acc);
    Ok(acc)
}

#[tauri::command]
fn list_accounts() -> Vec<serde_json::Value> {
    let settings = Settings::load();
    store::load_accounts()
        .iter()
        .map(|a| {
            serde_json::json!({
                "id": a.id,
                "name": a.name,
                "uuid": a.uuid,
                "kind": a.kind,
                "active": settings.active_account.as_deref() == Some(a.id.as_str())
            })
        })
        .collect()
}

#[tauri::command]
fn set_active_account(id: String) {
    store::Settings::update(|s| {
        s.active_account = Some(id);
    });
}

#[tauri::command]
fn delete_account(id: String) -> Result<(), String> {
    let mut accs = store::load_accounts();
    accs.retain(|a| a.id != id);
    store::save_accounts(&accs);
    store::remove_msa_token(&id);
    let next_acc = accs.first().map(|a| a.id.clone());
    store::Settings::update(|s| {
        if s.active_account.as_deref() == Some(id.as_str()) {
            s.active_account = next_acc;
        }
    });
    Ok(())
}

#[tauri::command]
fn open_game_dir() -> Result<(), String> {
    let dir = store::active_game_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open_target(dir.as_os_str())
}

#[tauri::command]
fn open_data_dir() -> Result<(), String> {
    let dir = store::root();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open_target(dir.as_os_str())
}

#[tauri::command]
fn open_mods_dir(ptype: String) -> Result<(), String> {
    let dir = mods::dir_for(&ptype);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open_target(dir.as_os_str())
}

fn validate_external_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| "Invalid URL".to_string())?;
    if rest.is_empty()
        || url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`'))
    {
        return Err("Invalid URL".into());
    }
    Ok(())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    validate_external_url(&url)?;
    open_target(std::ffi::OsStr::new(&url))
}

fn is_allowed_import_ext(ptype: &str, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if ptype == "mod" {
        lower.ends_with(".jar") || lower.ends_with(".zip")
    } else {
        lower.ends_with(".zip")
    }
}

#[tauri::command]
async fn import_paths(ptype: String, paths: Vec<String>) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        const MAX_IMPORT_BYTES: u64 = 256 * 1024 * 1024;
        let canon_ptype = mods::canonical_ptype(&ptype);
        let dir = mods::dir_for(canon_ptype);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut imported = Vec::new();
        for raw in paths {
            let p = std::path::PathBuf::from(&raw);
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_IMPORT_BYTES {
                continue;
            }
            let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            if mojang::validate_single_segment(&name).is_err() {
                continue;
            }
            if !is_allowed_import_ext(canon_ptype, &name) {
                continue;
            }
            let dest = dir.join(&name);
            if dest == p
                || (dest.exists()
                    && std::fs::canonicalize(&dest).ok() == std::fs::canonicalize(&p).ok())
            {
                imported.push(name);
                continue;
            }
            if std::fs::copy(&p, &dest).is_ok() {
                imported.push(name);
            }
        }
        if imported.is_empty() {
            return Err(if canon_ptype == "mod" {
                "Only .jar / .zip files are supported".into()
            } else {
                "Only .zip files are supported".into()
            });
        }
        Ok(imported)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_content(ptype: String) -> Result<serde_json::Value, String> {
    use std::io::Write as _;
    let ptype = mods::canonical_ptype(&ptype);
    let files = mods::list(ptype);
    if files.is_empty() {
        return Err("Nothing to export in this folder".into());
    }
    let (title, default_name) = match ptype {
        "resourcepack" => ("Export resourcepacks", "rime-resourcepacks.zip"),
        "shaderpack" => ("Export shaderpacks", "rime-shaderpacks.zip"),
        _ => ("Export mods", "rime-mods.zip"),
    };
    let Some(handle) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("ZIP archive", &["zip"])
        .set_file_name(default_name)
        .save_file()
        .await
    else {
        return Ok(serde_json::json!({ "cancelled": true, "count": 0 }));
    };
    let dest = handle.path().to_path_buf();
    let dir = mods::dir_for(ptype);
    tokio::task::spawn_blocking(move || {
        let out_file =
            std::fs::File::create(&dest).map_err(|e| format!("Could not create zip: {e}"))?;
        let mut zip = zip::ZipWriter::new(out_file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut exported = 0usize;
        for name in &files {
            let src = dir.join(name);
            let Ok(mut f) = std::fs::File::open(&src) else {
                continue;
            };
            zip.start_file(name, opts).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
            exported += 1;
        }
        zip.finish().map_err(|e| e.to_string())?.flush().ok();
        Ok(serde_json::json!({
            "cancelled": false,
            "count": exported,
            "path": dest.to_string_lossy(),
            "display_path": store::display_path(&dest)
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn import_file(ptype: String) -> Result<Vec<String>, String> {
    let canon_ptype = mods::canonical_ptype(&ptype);
    let dir = mods::dir_for(canon_ptype);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exts: Vec<&str> = if canon_ptype == "mod" {
        vec!["jar", "zip"]
    } else {
        vec!["zip"]
    };
    let (title, filter) = match canon_ptype {
        "resourcepack" => ("Import resourcepacks", "Resourcepacks"),
        "shaderpack" => ("Import shaderpacks", "Shaderpacks"),
        _ => ("Import mods", "Mods"),
    };
    let Some(handles) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter(filter, &exts)
        .set_directory(dir.clone())
        .pick_files()
        .await
    else {
        return Ok(Vec::new());
    };
    let paths: Vec<std::path::PathBuf> = handles.into_iter().map(|h| h.path().to_path_buf()).collect();
    tokio::task::spawn_blocking(move || {
        const MAX_IMPORT_BYTES: u64 = 256 * 1024 * 1024;
        let mut imported = Vec::new();
        for p in paths {
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_IMPORT_BYTES {
                continue;
            }
            let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            if mojang::validate_single_segment(&name).is_err()
                || !is_allowed_import_ext(canon_ptype, &name)
            {
                continue;
            }
            let dest = dir.join(&name);
            if dest == p
                || (dest.exists()
                    && std::fs::canonicalize(&dest).ok() == std::fs::canonicalize(&p).ok())
            {
                imported.push(name);
                continue;
            }
            if std::fs::copy(&p, &dest).is_ok() {
                imported.push(name);
            }
        }
        Ok(imported)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn import_data(ptype: String, filename: String, data_b64: String) -> Result<(), String> {
    const MAX_IMPORT_BYTES: usize = 256 * 1024 * 1024;
    mojang::validate_single_segment(&filename)?;
    let ptype = mods::canonical_ptype(&ptype);
    if !is_allowed_import_ext(ptype, &filename) {
        return Err("Only .jar / .zip files are supported".into());
    }
    let trimmed = data_b64.trim();
    if trimmed.len() > (MAX_IMPORT_BYTES / 3 + 2) * 4 {
        return Err("File is too large (max 256 MB)".into());
    }
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|e| format!("Invalid data: {e}"))?;
    if data.is_empty() || data.len() > MAX_IMPORT_BYTES {
        return Err("File is empty or exceeds 256 MB limit".into());
    }
    let dir = mods::dir_for(ptype);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    store::write_bytes_atomic(&dir.join(&filename), &data)?;
    Ok(())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn hw_accel_env_with_nvidia(enabled: bool, nvidia: bool) -> Vec<(&'static str, &'static str)> {
    if enabled {
        if nvidia {
            // Keep OpenGL GPU acceleration active on NVIDIA while avoiding WebKitGTK GBM DMA-BUF blanking.
            vec![("WEBKIT_DISABLE_DMABUF_RENDERER", "1")]
        } else {
            Vec::new()
        }
    } else {
        vec![
            ("LIBGL_ALWAYS_SOFTWARE", "1"),
            ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        ]
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn hw_accel_env(enabled: bool) -> Vec<(&'static str, &'static str)> {
    let nvidia = std::path::Path::new("/sys/module/nvidia").exists();
    hw_accel_env_with_nvidia(enabled, nvidia)
}

fn main() {
    store::migrate_legacy_root();
    #[cfg(target_os = "linux")]
    {
        let set_default = |k: &str, v: &str| {
            if std::env::var_os(k).is_none() {
                std::env::set_var(k, v);
            }
        };
        let boot_hw_accel = Settings::load().hw_accel;
        if std::env::var_os("RIME_GPU").is_none() {
            for (k, v) in hw_accel_env(boot_hw_accel) {
                set_default(k, v);
            }
        }
        set_default("GDK_BACKEND", "x11,wayland");
        set_default("GTK_THEME", "Adwaita:dark");
    }
    store::ensure_dirs();
    store::cleanup_legacy_meta();
    mods::prune_trash();
    tauri::Builder::default()
        .setup(|app| {
            bridge::register_app_handle(app.handle().clone());
            let s = Settings::load();
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_icon(tauri::include_image!("icons/icon.png"));
                if !s.setup_done {
                    apply_window_mode(&win, true);
                }
            }
            discord::sync_settings(s);
            discord::start_monitor();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_setup_window_mode,
            get_system_info,
            check_environment,
            install_essential_java,
            list_versions,
            install_version,
            install_loader,
            list_loader_versions,
            list_profiles,
            set_active_profile,
            delete_profile,
            uninstall_version,
            launch_active,
            launch_server,
            catalog::search_catalog,
            catalog::get_catalog_project,
            catalog::install_catalog_item,
            wallpapers::list_custom_wallpapers,
            wallpapers::upload_custom_wallpaper,
            wallpapers::get_custom_wallpaper_data,
            wallpapers::delete_custom_wallpaper,
            mc_options::get_mc_options,
            mc_options::set_mc_options,
            bridge::get_bridge_status,
            bridge::bridge_trigger_gc,
            perf::perf_preview,
            win_gpu_pref_apply,
            win_gpu_pref_reset,
            set_ultra_performance,
            servers::list_servers,
            servers::import_minecraft_servers,
            servers::export_minecraft_servers,
            servers::sync_minecraft_servers,
            servers::add_server,
            servers::delete_server,
            servers::toggle_server_favorite,
            servers::ping_server,
            servers::ping_all_servers,
            servers::ping_address,
            get_settings,
            set_settings,
            discord::get_discord_status,
            read_game_log,
            open_log_file,
            pick_java_file,
            list_mods_meta,
            rescan_mods_meta,
            dedupe_mods,
            missing_mod_depends,
            list_mods,
            delete_mod,
            undo_delete_mod,
            toggle_mod,
            toggle_all_mods,
            begin_ms_login,
            poll_ms_login,
            cancel_ms_login,
            login_offline,
            list_accounts,
            skins::skin_texture,
            skins::upload_skin,
            skins::remove_skin,
            skins::get_wardrobe_state,
            skins::set_skin_data,
            skins::set_skin_model,
            skins::set_cape_data,
            skins::upload_cape,
            skins::remove_cape,
            skins::delete_wardrobe_item,
            skins::import_mojang_skin,
            skins::search_online_skins,
            skins::search_online_capes,
            skins::equip_online_texture,
            set_active_account,
            delete_account,
            open_game_dir,
            open_data_dir,
            open_mods_dir,
            open_url,
            import_paths,
            import_file,
            export_content,
            import_data,
            minecraft_running,
            stop_game
        ])
        .run(tauri::generate_context!())
        .expect("error while running RimeLauncher");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_png(w: u32, h: u32) -> Vec<u8> {
        let mut b = Vec::with_capacity(33);
        b.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 0, 0]);
        b
    }

    #[test]
    fn validate_skin_png_accepts_standard_and_hd_ratios() {
        assert_eq!(skins::validate_skin_png(&fake_png(64, 64)).unwrap(), (64, 64, "classic".into()));
        assert_eq!(skins::validate_skin_png(&fake_png(64, 32)).unwrap(), (64, 32, "classic".into()));
        assert_eq!(skins::validate_skin_png(&fake_png(128, 128)).unwrap(), (128, 128, "classic".into()));
    }

    #[test]
    fn validate_skin_png_rejects_bad_headers_and_aspect() {
        assert!(skins::validate_skin_png(b"not a png").is_err());
        assert!(skins::validate_skin_png(&fake_png(32, 32)).is_err());
        assert!(skins::validate_skin_png(&fake_png(100, 75)).is_err());
    }

    #[test]
    fn validate_external_url_blocks_schemes_and_whitespace() {
        assert!(validate_external_url("https://rimelauncher.vercel.app").is_ok());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("https://example.com/a b").is_err());
        assert!(validate_external_url("https://example.com/\"evil\"").is_err());
    }

    #[test]
    fn manifest_path_validators_block_traversal() {
        assert!(mojang::validate_single_segment("1.21.4").is_ok());
        assert!(mojang::validate_single_segment("../evil").is_err());
        assert!(mojang::validate_single_segment("a\\b").is_err());
        assert!(mojang::validate_safe_rel_path("com/mojang/authlib/authlib.jar").is_ok());
        assert!(mojang::validate_safe_rel_path("../etc/passwd").is_err());
        assert!(mojang::validate_safe_rel_path("/abs/path").is_err());
        assert_eq!(mods::canonical_ptype("../../etc"), "mod");
        assert_eq!(mods::canonical_ptype("shaderpack"), "shaderpack");
    }

    #[test]
    fn gpu_rendering_is_default_and_nvidia_disables_only_dmabuf() {
        assert_eq!(Settings::default().hw_accel, true);
        assert!(hw_accel_env_with_nvidia(true, false).is_empty());
        assert_eq!(
            hw_accel_env_with_nvidia(true, true),
            vec![("WEBKIT_DISABLE_DMABUF_RENDERER", "1")]
        );
        assert_eq!(
            hw_accel_env_with_nvidia(false, false),
            vec![
                ("LIBGL_ALWAYS_SOFTWARE", "1"),
                ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
            ]
        );
    }

    #[test]
    fn options_write_rejected_while_minecraft_is_running() {
        assert!(ensure_game_stopped_for_options(true).is_err());
        assert!(ensure_game_stopped_for_options(false).is_ok());
    }
}
