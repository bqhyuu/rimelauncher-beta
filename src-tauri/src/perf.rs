use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Low,
    Mid,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuVendor {
    Intel,
    Nvidia,
    Amd,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    Hardware,
    Software,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HwProfile {
    pub ram_gb: u32,
    pub cores: u32,
    pub tier: Tier,
    pub gpu_vendors: Vec<GpuVendor>,
    pub os: &'static str,
}

pub fn classify_tier(ram_gb: u32, cores: u32) -> Tier {
    if ram_gb <= 4 || cores <= 2 {
        Tier::Low
    } else if ram_gb >= 16 && cores >= 8 {
        Tier::High
    } else {
        Tier::Mid
    }
}

pub fn recommended_heap_mb(ram_gb: u32) -> u32 {
    match ram_gb {
        0 | 1 => 1024,
        2..=4 => 2048,
        5..=8 => 3072,
        9..=16 => 4096,
        _ => 6144,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcMode {
    G1,
    Zgc,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmsMode {
    Auto,
    Quarter,
    Half,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JvmTuneOpts {
    pub gc_mode: GcMode,
    pub gc_pause_ms: u32,
    pub xms_mode: XmsMode,
    pub str_dedup: bool,
    pub compact_headers: bool,
}

impl Default for JvmTuneOpts {
    fn default() -> Self {
        Self {
            gc_mode: GcMode::G1,
            gc_pause_ms: 50,
            xms_mode: XmsMode::Auto,
            str_dedup: true,
            compact_headers: true,
        }
    }
}

impl JvmTuneOpts {
    pub fn from_settings(s: &crate::store::Settings) -> Self {
        let gc_mode = match s.perf_gc_mode.trim().to_ascii_lowercase().as_str() {
            "zgc" => GcMode::Zgc,
            "off" | "none" => GcMode::Off,
            _ => GcMode::G1,
        };
        let xms_mode = match s.perf_xms_mode.trim().to_ascii_lowercase().as_str() {
            "quarter" | "25" => XmsMode::Quarter,
            "half" | "50" => XmsMode::Half,
            "full" | "100" => XmsMode::Full,
            _ => XmsMode::Auto,
        };
        Self {
            gc_mode,
            gc_pause_ms: s.perf_gc_pause_ms.clamp(20, 200),
            xms_mode,
            str_dedup: s.perf_str_dedup,
            compact_headers: s.perf_compact_headers,
        }
    }
}

pub fn jvm_flags_custom(
    heap_mb: u32,
    tier: Tier,
    java_major: u32,
    opts: JvmTuneOpts,
) -> Vec<String> {
    let safe_heap = heap_mb.max(512);
    let xms = match opts.xms_mode {
        XmsMode::Auto => match tier {
            Tier::Low => 512.min(safe_heap / 4).max(256),
            Tier::Mid => (safe_heap / 2).max(256),
            Tier::High => safe_heap,
        },
        XmsMode::Quarter => 512.min(safe_heap / 4).max(256),
        XmsMode::Half => (safe_heap / 2).max(256),
        XmsMode::Full => safe_heap,
    };
    let mut flags = vec![format!("-Xms{xms}M"), format!("-Xmx{safe_heap}M")];

    let effective_gc = if opts.gc_mode == GcMode::Zgc && java_major < 21 {
        GcMode::G1
    } else {
        opts.gc_mode
    };

    match effective_gc {
        GcMode::G1 => {
            flags.push("-XX:+UseG1GC".into());
            flags.push(format!(
                "-XX:MaxGCPauseMillis={}",
                opts.gc_pause_ms.clamp(20, 200)
            ));
            if opts.str_dedup {
                flags.push("-XX:+UseStringDeduplication".into());
            }
        }
        GcMode::Zgc => {
            flags.push("-XX:+UseZGC".into());
            if matches!(java_major, 21 | 22) {
                flags.push("-XX:+ZGenerational".into());
            }
            if opts.str_dedup {
                flags.push("-XX:+UseStringDeduplication".into());
            }
        }
        GcMode::Off => {}
    }

    if opts.compact_headers && matches!(java_major, 25 | 26) {
        flags.push("-XX:+UseCompactObjectHeaders".into());
    }
    flags
}

pub fn jvm_flags(heap_mb: u32, tier: Tier, java_major: u32) -> Vec<String> {
    jvm_flags_custom(heap_mb, tier, java_major, JvmTuneOpts::default())
}

pub fn detect_renderer(log_text: &str) -> Renderer {
    for line in log_text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(idx) = lower.find("opengl renderer:") {
            let val = lower[idx + "opengl renderer:".len()..].trim();
            if val.is_empty() {
                continue;
            }
            if val.contains("llvmpipe") || val.contains("softpipe") || val.contains("swrast") {
                return Renderer::Software;
            }
            return Renderer::Hardware;
        }
    }
    Renderer::Unknown
}

pub fn renderer_from_saved(saved: Option<&str>) -> Renderer {
    match saved.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("software") => Renderer::Software,
        Some("hardware") => Renderer::Hardware,
        Some(other) if !other.is_empty() => detect_renderer(other),
        _ => Renderer::Unknown,
    }
}

pub fn gpu_env_custom(
    vendors: &[GpuVendor],
    renderer: Renderer,
    os: &str,
    glthread: bool,
    shader_cache_gb: u32,
    prime_mode: &str,
) -> Vec<(String, String)> {
    if os != "linux" {
        return Vec::new();
    }
    let mut distinct: Vec<GpuVendor> = Vec::new();
    for &v in vendors {
        if !distinct.contains(&v) {
            distinct.push(v);
        }
    }
    let has_nvidia = distinct.contains(&GpuVendor::Nvidia);
    let real_gpus = distinct
        .iter()
        .filter(|v| matches!(v, GpuVendor::Intel | GpuVendor::Nvidia | GpuVendor::Amd))
        .count();
    let is_hybrid = real_gpus >= 2 && !prime_mode.trim().eq_ignore_ascii_case("off");
    let cache_gb = shader_cache_gb.clamp(1, 16);

    let mut env = Vec::new();
    if glthread && renderer != Renderer::Software {
        env.push(("mesa_glthread".into(), "true".into()));
    }
    env.push(("MESA_SHADER_CACHE_MAX_SIZE".into(), format!("{cache_gb}G")));
    env.push(("MESA_DISK_CACHE_DATABASE".into(), "1".into()));

    if has_nvidia {
        env.push(("__GL_THREADED_OPTIMIZATIONS".into(), "1".into()));
    }
    if is_hybrid {
        if has_nvidia {
            env.push(("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into()));
            env.push(("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into()));
        } else {
            env.push(("DRI_PRIME".into(), "1".into()));
        }
    }
    env
}

pub fn gpu_env(vendors: &[GpuVendor], renderer: Renderer, os: &str) -> Vec<(String, String)> {
    gpu_env_custom(vendors, renderer, os, true, 4, "auto")
}

pub fn set_launcher_background(on: bool) {
    // On Linux, raising nice via setpriority(PRIO_PROCESS, 0, +5) cannot be reversed
    // back to 0 without CAP_SYS_NICE (EACCES), which would leave the launcher throttled
    // for its entire lifetime after the first session. Only apply on Windows where
    // SetPriorityClass(BELOW_NORMAL <-> NORMAL) is cleanly reversible.
    #[cfg(windows)]
    {
        const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn SetPriorityClass(hProcess: *mut core::ffi::c_void, dwPriorityClass: u32) -> i32;
        }
        let cls = if on {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), cls);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn win_gpu_pref_deletions(recorded: &[String], present: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for rec in recorded {
        if let Some(found) = present.iter().find(|p| p.eq_ignore_ascii_case(rec)) {
            if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(found)) {
                out.push(found.clone());
            }
        }
    }
    out
}

#[cfg(windows)]
mod win_reg {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr;

    type HKEY = *mut core::ffi::c_void;
    const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_NO_MORE_ITEMS: u32 = 259;
    const MAX_ENUM_ENTRIES: u32 = 4096;
    const MAX_VALUE_NAME_CHARS: usize = 2048;
    const GPU_PREF_SUBKEY: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hKey: HKEY,
            lpSubKey: *const u16,
            Reserved: u32,
            lpClass: *mut u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const core::ffi::c_void,
            phkResult: *mut HKEY,
            lpdwDisposition: *mut u32,
        ) -> u32;
        fn RegOpenKeyExW(
            hKey: HKEY,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut HKEY,
        ) -> u32;
        fn RegSetValueExW(
            hKey: HKEY,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> u32;
        fn RegEnumValueW(
            hKey: HKEY,
            dwIndex: u32,
            lpValueName: *mut u16,
            lpcchValueName: *mut u32,
            lpReserved: *mut u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> u32;
        fn RegDeleteValueW(hKey: HKEY, lpValueName: *const u16) -> u32;
        fn RegCloseKey(hKey: HKEY) -> u32;
    }

    fn wide_z(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn collect_managed_javaws(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
        if depth > 5 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_managed_javaws(&p, depth + 1, out);
            } else if p
                .file_name()
                .map(|n| {
                    let s = n.to_string_lossy();
                    s.eq_ignore_ascii_case("javaw.exe") || s.eq_ignore_ascii_case("java.exe")
                })
                .unwrap_or(false)
            {
                out.push(p);
            }
        }
    }

    fn is_valid_java_exe_path(raw: &str) -> bool {
        let p = Path::new(raw);
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        (name.eq_ignore_ascii_case("javaw.exe") || name.eq_ignore_ascii_case("java.exe"))
            && p.is_file()
    }

    pub fn discover_candidate_paths(explicit: &str) -> Vec<String> {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            if is_valid_java_exe_path(trimmed) {
                return vec![trimmed.to_string()];
            }
            return Vec::new();
        }
        let mut paths = Vec::new();
        let settings = crate::store::Settings::load();
        if !settings.java_path.trim().is_empty() && is_valid_java_exe_path(settings.java_path.trim()) {
            paths.push(settings.java_path.trim().to_string());
        }
        let mut found = Vec::new();
        collect_managed_javaws(&crate::store::root().join("javas"), 0, &mut found);
        for p in found {
            let s = p.to_string_lossy().into_owned();
            if !paths.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                paths.push(s);
            }
        }
        paths
    }

    pub fn set_high_perf_for(paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let subkey = wide_z(GPU_PREF_SUBKEY);
        let val_data = wide_z("GpuPreference=2;");
        let mut hkey: HKEY = ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                ptr::null_mut(),
                0,
                KEY_SET_VALUE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("RegCreateKeyExW failed with code {rc}"));
        }
        let mut written_now = Vec::new();
        let mut last_err: Option<String> = None;
        for p in paths {
            let vname = wide_z(p);
            let wrc = unsafe {
                RegSetValueExW(
                    hkey,
                    vname.as_ptr(),
                    0,
                    REG_SZ,
                    val_data.as_ptr() as *const u8,
                    (val_data.len() * 2) as u32,
                )
            };
            if wrc == ERROR_SUCCESS {
                written_now.push(p.clone());
            } else {
                last_err = Some(format!("RegSetValueExW failed with code {wrc}"));
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if !written_now.is_empty() {
            crate::store::Settings::update(|s| {
                for p in &written_now {
                    if !s.perf_win_gpu_written.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                        s.perf_win_gpu_written.push(p.clone());
                    }
                }
            });
        }
        if let Some(e) = last_err {
            return Err(e);
        }
        Ok(())
    }

    pub fn reset_recorded() -> Result<(), String> {
        let recorded = crate::store::Settings::load().perf_win_gpu_written;
        if recorded.is_empty() {
            return Ok(());
        }
        let subkey = wide_z(GPU_PREF_SUBKEY);
        let mut hkey: HKEY = ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            crate::store::Settings::update(|s| s.perf_win_gpu_written.clear());
            return Ok(());
        }
        let mut present = Vec::new();
        for idx in 0..MAX_ENUM_ENTRIES {
            let mut buf = vec![0u16; MAX_VALUE_NAME_CHARS];
            let mut len = MAX_VALUE_NAME_CHARS as u32;
            let erc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if erc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if erc == ERROR_SUCCESS {
                present.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
        let to_delete = super::win_gpu_pref_deletions(&recorded, &present);
        for name in &to_delete {
            let wname = wide_z(name);
            unsafe {
                let _ = RegDeleteValueW(hkey, wname.as_ptr());
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        crate::store::Settings::update(|s| s.perf_win_gpu_written.clear());
        Ok(())
    }
}

pub fn win_gpu_pref_apply(javaw_path: &str) -> Result<(), String> {
    if !crate::store::Settings::load().perf_win_gpu_pref {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let targets = win_reg::discover_candidate_paths(javaw_path);
        win_reg::set_high_perf_for(&targets)
    }
    #[cfg(not(windows))]
    {
        let _ = javaw_path;
        Ok(())
    }
}

pub fn win_gpu_pref_reset() -> Result<(), String> {
    #[cfg(windows)]
    {
        win_reg::reset_recorded()
    }
    #[cfg(not(windows))]
    {
        crate::store::Settings::update(|s| s.perf_win_gpu_written.clear());
        Ok(())
    }
}

pub fn perf_options(
    base: &crate::mc_options::McOptions,
    tier: Tier,
) -> crate::mc_options::McOptions {
    let sim_target = match tier {
        Tier::Low => 6,
        Tier::Mid => 7,
        Tier::High => 8,
    };
    let mut out = base.clone();
    out.simulation_distance = base.simulation_distance.min(sim_target);
    if base.prioritize_chunk_updates == 0 {
        out.prioritize_chunk_updates = 1;
    }
    out.biome_blend_radius = base.biome_blend_radius.min(2);
    out.entity_distance_scaling = base.entity_distance_scaling.min(0.75);
    out.cloud_range = base.cloud_range.min(32);
    out
}

pub fn ultra_options(base: &crate::mc_options::McOptions) -> crate::mc_options::McOptions {
    let mut out = base.clone();
    out.render_distance = 8;
    out.simulation_distance = base.simulation_distance.min(6);
    out.graphics_mode = 0;
    out.particles = 2;
    out.entity_shadows = false;
    out.ambient_occlusion = false;
    out.render_clouds = false;
    out.mipmap_levels = 1;
    out.biome_blend_radius = 0;
    out.enable_vsync = false;
    out.max_fps = base.max_fps.max(260);
    out
}

pub fn ultra_revert(
    backup: Option<crate::mc_options::McOptions>,
    tier: Tier,
) -> crate::mc_options::McOptions {
    match backup {
        Some(saved) => saved,
        None => perf_options(&crate::mc_options::McOptions::default(), tier),
    }
}

pub fn ultra_revert_from(
    current: &crate::mc_options::McOptions,
    backup: Option<crate::mc_options::McOptions>,
    tier: Tier,
) -> crate::mc_options::McOptions {
    if backup.is_some() {
        return ultra_revert(backup, tier);
    }
    let mut base = ultra_revert(None, tier);
    base.lang = current.lang.clone();
    base.fov_deg = current.fov_deg;
    base.gamma = current.gamma;
    base
}

#[derive(Debug, Clone, Serialize)]
pub struct PerfPreview {
    pub hw: HwProfile,
    pub heap_mb: u32,
    pub java_major: u32,
    pub jvm_flags: Vec<String>,
    pub env: Vec<(String, String)>,
    pub renderer: Renderer,
    pub suggest_ultra: bool,
}

pub fn preview_for(
    hw: &HwProfile,
    heap_mb: u32,
    java_major: u32,
    renderer: Renderer,
) -> PerfPreview {
    PerfPreview {
        hw: hw.clone(),
        heap_mb,
        java_major,
        jvm_flags: jvm_flags(heap_mb, hw.tier, java_major),
        env: gpu_env(&hw.gpu_vendors, renderer, hw.os),
        renderer,
        suggest_ultra: renderer == Renderer::Software,
    }
}

fn active_local_java_major(settings: &crate::store::Settings) -> u32 {
    let profiles: Vec<crate::store::Profile> =
        crate::store::read_json(&crate::store::root().join("profiles.json")).unwrap_or_default();
    let active = settings
        .active_profile
        .as_ref()
        .and_then(|id| profiles.iter().find(|p| &p.id == id))
        .or_else(|| profiles.first());
    let Some(prof) = active else {
        return 21;
    };
    if crate::mojang::validate_single_segment(&prof.version_id).is_err() {
        return 21;
    }
    let vroot = crate::store::root().join("versions");
    let child_path = vroot
        .join(&prof.version_id)
        .join(format!("{}.json", prof.version_id));
    let Some(child) = crate::store::read_json::<crate::mojang::VersionJson>(&child_path) else {
        return 21;
    };
    let mut parents = Vec::new();
    let mut cur = child.inherits_from.clone();
    for _ in 0..4 {
        let Some(pid) = cur else { break };
        if crate::mojang::validate_single_segment(&pid).is_err() {
            break;
        }
        let ppath = vroot.join(&pid).join(format!("{pid}.json"));
        let Some(pj) = crate::store::read_json::<crate::mojang::VersionJson>(&ppath) else {
            break;
        };
        cur = pj.inherits_from.clone();
        parents.push(pj);
    }
    crate::java::required_major(&child, &parents)
}

#[tauri::command]
pub fn perf_preview() -> PerfPreview {
    let hw = probe();
    let settings = crate::store::Settings::load();
    let heap_mb = if settings.ram_auto {
        recommended_heap_mb(hw.ram_gb)
    } else {
        let max_ram = crate::store::max_ram_gb() as f64;
        let raw_ram = if settings.ram_gb.is_finite() {
            settings.ram_gb
        } else {
            4.0
        };
        (raw_ram.clamp(1.0, max_ram) * 1024.0) as u32
    };
    let java_major = active_local_java_major(&settings);
    let renderer = renderer_from_saved(settings.last_renderer.as_deref());
    let mut p = preview_for(&hw, heap_mb, java_major, renderer);
    if settings.perf_jvm {
        p.jvm_flags = jvm_flags_custom(
            heap_mb,
            hw.tier,
            java_major,
            JvmTuneOpts::from_settings(&settings),
        );
    } else {
        p.jvm_flags = vec![format!("-Xmx{heap_mb}M")];
    }
    if settings.perf_gpu_env {
        p.env = gpu_env_custom(
            &hw.gpu_vendors,
            renderer,
            hw.os,
            settings.perf_glthread,
            settings.perf_shader_cache_gb,
            &settings.perf_prime_mode,
        );
    } else {
        p.env.clear();
    }
    p
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_gpu_vendor_id(raw: &str) -> Option<GpuVendor> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    Some(match trimmed.as_str() {
        "0x8086" => GpuVendor::Intel,
        "0x10de" => GpuVendor::Nvidia,
        "0x1002" => GpuVendor::Amd,
        _ => GpuVendor::Other,
    })
}

#[cfg(target_os = "linux")]
fn detect_linux_gpu_vendors() -> Vec<GpuVendor> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut names: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let suffix = name.strip_prefix("card")?;
            if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some((name, e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));

    let mut vendors = Vec::new();
    for (_, path) in names {
        if let Ok(raw) = std::fs::read_to_string(path.join("device").join("vendor")) {
            if let Some(v) = parse_gpu_vendor_id(&raw) {
                if !vendors.contains(&v) {
                    vendors.push(v);
                }
            }
        }
    }
    vendors
}

pub fn probe() -> HwProfile {
    let ram_gb = crate::store::system_memory_gb().max(1);
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(2)
        .max(1);
    let tier = classify_tier(ram_gb, cores);
    #[cfg(target_os = "linux")]
    let gpu_vendors = detect_linux_gpu_vendors();
    #[cfg(not(target_os = "linux"))]
    let gpu_vendors = Vec::new();

    HwProfile {
        ram_gb,
        cores,
        tier,
        gpu_vendors,
        os: std::env::consts::OS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_table_is_contiguous_and_bounded() {
        assert_eq!(recommended_heap_mb(2), 2048);
        assert_eq!(recommended_heap_mb(4), 2048);
        assert_eq!(recommended_heap_mb(5), 3072);
        assert_eq!(recommended_heap_mb(8), 3072);
        assert_eq!(recommended_heap_mb(12), 4096);
        assert_eq!(recommended_heap_mb(16), 4096);
        assert_eq!(recommended_heap_mb(32), 6144);
    }

    #[test]
    fn heap_never_exceeds_machine_or_collapses_to_zero() {
        assert!(recommended_heap_mb(0) >= 1024);
        assert!(recommended_heap_mb(1) <= 1024);
        assert!(recommended_heap_mb(4096) <= 6144);
    }

    #[test]
    fn tier_uses_both_ram_and_cores() {
        assert_eq!(classify_tier(4, 2), Tier::Low);
        assert_eq!(classify_tier(16, 2), Tier::Low);
        assert_eq!(classify_tier(8, 4), Tier::Mid);
        assert_eq!(classify_tier(32, 8), Tier::High);
    }

    #[test]
    fn probe_survives_unavailable_parallelism() {
        let p = probe();
        assert!(p.cores >= 1);
        assert!(p.ram_gb >= 1);
    }

    #[test]
    fn parse_gpu_vendor_maps_pci_ids() {
        assert_eq!(parse_gpu_vendor_id("0x8086\n"), Some(GpuVendor::Intel));
        assert_eq!(parse_gpu_vendor_id("0x10DE\n"), Some(GpuVendor::Nvidia));
        assert_eq!(parse_gpu_vendor_id("0x1002"), Some(GpuVendor::Amd));
        assert_eq!(parse_gpu_vendor_id("0x1af4"), Some(GpuVendor::Other));
        assert_eq!(parse_gpu_vendor_id("  "), None);
    }

    #[test]
    fn low_tier_keeps_xms_below_xmx_and_never_pretouches() {
        let f = jvm_flags(2048, Tier::Low, 21);
        assert!(f.contains(&"-Xmx2048M".to_string()));
        assert!(f.contains(&"-Xms512M".to_string()));
        assert!(!f.iter().any(|a| a.contains("AlwaysPreTouch")));
    }

    #[test]
    fn high_tier_pins_xms_to_xmx() {
        let f = jvm_flags(6144, Tier::High, 21);
        assert!(f.contains(&"-Xms6144M".to_string()));
    }

    #[test]
    fn always_emits_g1_with_pause_target() {
        let f = jvm_flags(4096, Tier::Mid, 21);
        assert!(f.contains(&"-XX:+UseG1GC".to_string()));
        assert!(f.contains(&"-XX:MaxGCPauseMillis=50".to_string()));
        assert!(f.contains(&"-XX:+UseStringDeduplication".to_string()));
    }

    #[test]
    fn compact_object_headers_only_on_java_25_and_26() {
        for major in [17, 21, 24, 27, 28] {
            assert!(
                !jvm_flags(4096, Tier::Mid, major)
                    .iter()
                    .any(|a| a.contains("UseCompactObjectHeaders")),
                "major {major}"
            );
        }
        for major in [25, 26] {
            assert!(
                jvm_flags(4096, Tier::Mid, major)
                    .contains(&"-XX:+UseCompactObjectHeaders".to_string()),
                "major {major}"
            );
        }
    }

    #[test]
    fn never_emits_aikar_server_flags() {
        for tier in [Tier::Low, Tier::Mid, Tier::High] {
            let f = jvm_flags(6144, tier, 25).join(" ");
            for banned in [
                "G1NewSizePercent",
                "G1MaxNewSizePercent",
                "G1HeapRegionSize",
                "InitiatingHeapOccupancyPercent",
            ] {
                assert!(!f.contains(banned), "{banned} leaked for {tier:?}");
            }
        }
    }

    #[test]
    fn single_vendor_gets_glthread_and_shader_cache_but_no_offload() {
        let e = gpu_env(&[GpuVendor::Intel], Renderer::Hardware, "linux");
        let m: std::collections::HashMap<_, _> = e.into_iter().collect();
        assert_eq!(m.get("mesa_glthread").map(String::as_str), Some("true"));
        assert_eq!(m.get("MESA_SHADER_CACHE_MAX_SIZE").map(String::as_str), Some("4G"));
        assert_eq!(m.get("MESA_DISK_CACHE_DATABASE").map(String::as_str), Some("1"));
        assert!(!m.contains_key("DRI_PRIME"));
        assert!(!m.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    }

    #[test]
    fn hybrid_nvidia_gets_prime_offload() {
        let e = gpu_env(&[GpuVendor::Intel, GpuVendor::Nvidia], Renderer::Hardware, "linux");
        let m: std::collections::HashMap<_, _> = e.into_iter().collect();
        assert_eq!(m.get("__NV_PRIME_RENDER_OFFLOAD").map(String::as_str), Some("1"));
        assert_eq!(m.get("__GLX_VENDOR_LIBRARY_NAME").map(String::as_str), Some("nvidia"));
        assert_eq!(m.get("__GL_THREADED_OPTIMIZATIONS").map(String::as_str), Some("1"));
    }

    #[test]
    fn hybrid_amd_gets_dri_prime() {
        let e = gpu_env(&[GpuVendor::Intel, GpuVendor::Amd], Renderer::Hardware, "linux");
        assert!(e.iter().any(|(k, v)| k == "DRI_PRIME" && v == "1"));
    }

    #[test]
    fn software_renderer_drops_glthread() {
        let e = gpu_env(&[GpuVendor::Intel], Renderer::Software, "linux");
        assert!(!e.iter().any(|(k, _)| k == "mesa_glthread"));
    }

    #[test]
    fn macos_and_windows_get_no_gpu_env() {
        assert!(gpu_env(&[GpuVendor::Intel], Renderer::Hardware, "macos").is_empty());
        assert!(gpu_env(&[GpuVendor::Intel], Renderer::Hardware, "windows").is_empty());
    }

    #[test]
    fn renderer_detected_from_game_log() {
        assert_eq!(
            detect_renderer("[Render thread/INFO]: OpenGL renderer: llvmpipe (LLVM 15.0.7, 256 bits)"),
            Renderer::Software
        );
        assert_eq!(
            detect_renderer("OpenGL renderer: Mesa Intel(R) UHD Graphics 620 (KBL GT2)"),
            Renderer::Hardware
        );
        assert_eq!(detect_renderer("OpenGL renderer: softpipe"), Renderer::Software);
        assert_eq!(detect_renderer("OpenGL renderer: llvmpipe"), Renderer::Software);
    }

    #[test]
    fn renderer_detection_tolerates_missing_or_truncated_logs() {
        assert_eq!(detect_renderer(""), Renderer::Unknown);
        assert_eq!(detect_renderer("[Render thread/INFO]: OpenGL rend"), Renderer::Unknown);
        assert!(gpu_env(&[GpuVendor::Intel], Renderer::Unknown, "linux")
            .iter()
            .any(|(k, _)| k == "mesa_glthread"));
    }

    #[test]
    fn reset_only_touches_paths_we_recorded() {
        let ours = vec!["C:\\Users\\x\\.rimelauncher\\javas\\temurin-21\\bin\\javaw.exe".to_string()];
        let foreign = "C:\\Program Files\\Blender\\blender.exe";
        let to_delete = win_gpu_pref_deletions(&ours, &[ours[0].clone(), foreign.to_string()]);
        assert_eq!(to_delete, ours);
    }

    #[test]
    fn performance_level_never_touches_anything_visible() {
        let base = crate::mc_options::McOptions::default();
        let out = perf_options(&base, Tier::Low);
        assert_eq!(out.render_distance, base.render_distance, "render distance is an Ultra lever");
        assert_eq!(out.graphics_mode, base.graphics_mode, "graphics mode is an Ultra lever");
    }

    #[test]
    fn performance_level_lowers_only_cpu_settings() {
        let out = perf_options(
            &crate::mc_options::McOptions {
                simulation_distance: 12,
                ..Default::default()
            },
            Tier::Low,
        );
        assert_eq!(out.simulation_distance, 6);
        assert_eq!(out.prioritize_chunk_updates, 1);
        assert_eq!(out.biome_blend_radius, 2);
    }

    #[test]
    fn never_raises_a_value_the_player_already_lowered() {
        let out = perf_options(
            &crate::mc_options::McOptions {
                simulation_distance: 5,
                ..Default::default()
            },
            Tier::Low,
        );
        assert_eq!(out.simulation_distance, 5);
    }

    #[test]
    fn ultra_applies_the_quality_levers() {
        let out = ultra_options(&crate::mc_options::McOptions::default());
        assert_eq!(out.render_distance, 8);
        assert_eq!(out.graphics_mode, 0);
        assert!(!out.entity_shadows);
        assert_eq!(out.biome_blend_radius, 0);
    }

    #[test]
    fn revert_without_a_backup_falls_back_to_performance_defaults() {
        let out = ultra_revert(None, Tier::Low);
        let expected = perf_options(&crate::mc_options::McOptions::default(), Tier::Low);
        assert_eq!(out.render_distance, expected.render_distance);
        assert_eq!(out.graphics_mode, expected.graphics_mode);
    }

    #[test]
    fn revert_restores_the_captured_backup_exactly() {
        let saved = crate::mc_options::McOptions {
            render_distance: 16,
            graphics_mode: 2,
            ..Default::default()
        };
        let out = ultra_revert(Some(saved.clone()), Tier::Low);
        assert_eq!(out.render_distance, 16);
        assert_eq!(out.graphics_mode, 2);
    }

    fn test_hw() -> HwProfile {
        HwProfile {
            ram_gb: 4,
            cores: 2,
            tier: Tier::Low,
            gpu_vendors: vec![GpuVendor::Intel],
            os: "linux",
        }
    }

    #[test]
    fn preview_reports_the_same_flags_launch_would_use() {
        let p = preview_for(&test_hw(), 2048, 25, Renderer::Hardware);
        assert_eq!(p.jvm_flags, jvm_flags(2048, Tier::Low, 25));
        assert_eq!(p.env, gpu_env(&[GpuVendor::Intel], Renderer::Hardware, "linux"));
    }

    #[test]
    fn ultra_is_suggested_only_under_software_rendering() {
        assert!(preview_for(&test_hw(), 2048, 25, Renderer::Software).suggest_ultra);
        assert!(!preview_for(&test_hw(), 2048, 25, Renderer::Hardware).suggest_ultra);
    }

    #[test]
    fn virtual_or_other_drm_card_does_not_trigger_hybrid_offload() {
        let e = gpu_env(&[GpuVendor::Intel, GpuVendor::Other], Renderer::Hardware, "linux");
        assert!(!e.iter().any(|(k, _)| k == "DRI_PRIME"));
    }

    #[test]
    fn revert_without_backup_preserves_current_lang_fov_and_gamma() {
        let current = crate::mc_options::McOptions {
            lang: "vi_vn".into(),
            fov_deg: 95,
            gamma: 0.5,
            render_distance: 8,
            graphics_mode: 0,
            ..Default::default()
        };
        let out = ultra_revert_from(&current, None, Tier::Low);
        assert_eq!(out.lang, "vi_vn");
        assert_eq!(out.fov_deg, 95);
        assert!((out.gamma - 0.5).abs() < 1e-9);
        assert_eq!(out.render_distance, 12);
        assert_eq!(out.graphics_mode, 1);
    }

    #[test]
    fn zgc_uses_generational_on_21_omits_on_23_and_falls_back_to_g1_on_17() {
        let opts = JvmTuneOpts {
            gc_mode: GcMode::Zgc,
            ..Default::default()
        };
        let j21 = jvm_flags_custom(4096, Tier::Mid, 21, opts);
        assert!(j21.contains(&"-XX:+UseZGC".to_string()));
        assert!(j21.contains(&"-XX:+ZGenerational".to_string()));
        assert!(!j21.iter().any(|f| f.contains("UseG1GC")));

        let j25 = jvm_flags_custom(4096, Tier::Mid, 25, opts);
        assert!(j25.contains(&"-XX:+UseZGC".to_string()));
        assert!(!j25.contains(&"-XX:+ZGenerational".to_string()));
        assert!(j25.contains(&"-XX:+UseCompactObjectHeaders".to_string()));

        let j17 = jvm_flags_custom(4096, Tier::Mid, 17, opts);
        assert!(j17.contains(&"-XX:+UseG1GC".to_string()));
        assert!(!j17.iter().any(|f| f.contains("UseZGC")));
    }

    #[test]
    fn custom_xms_pause_and_gpu_cache_options_are_respected() {
        let f = jvm_flags_custom(
            4096,
            Tier::High,
            25,
            JvmTuneOpts {
                gc_mode: GcMode::G1,
                gc_pause_ms: 35,
                xms_mode: XmsMode::Quarter,
                str_dedup: false,
                compact_headers: false,
            },
        );
        assert!(f.contains(&"-Xms512M".to_string()));
        assert!(f.contains(&"-XX:MaxGCPauseMillis=35".to_string()));
        assert!(!f.iter().any(|a| a.contains("UseStringDeduplication")));
        assert!(!f.iter().any(|a| a.contains("UseCompactObjectHeaders")));

        let e = gpu_env_custom(
            &[GpuVendor::Intel, GpuVendor::Nvidia],
            Renderer::Hardware,
            "linux",
            false,
            8,
            "off",
        );
        let m: std::collections::HashMap<_, _> = e.into_iter().collect();
        assert!(!m.contains_key("mesa_glthread"));
        assert_eq!(m.get("MESA_SHADER_CACHE_MAX_SIZE").map(String::as_str), Some("8G"));
        assert!(!m.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    }
}
