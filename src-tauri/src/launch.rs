use crate::java;
use crate::mojang;
use crate::store::{self, Account, Profile};
use std::collections::BTreeMap;
use std::fs;
use std::process::Stdio;
use tauri::Emitter;
/// Single-pass `${key}` substitution - prevents recursive expansion when a
/// substituted value itself contains `${...}` tokens.
pub(crate) fn subst_all(s: &str, map: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find("${") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 2..];
        if let Some(close) = after_open.find('}') {
            let key = &after_open[..close];
            if let Some(val) = map.get(key) {
                out.push_str(val);
            } else {
                out.push_str(&rest[open..open + 2 + close + 1]);
            }
            rest = &after_open[close + 1..];
        } else {
            out.push_str(&rest[open..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// Shell-quote-aware JVM argument splitter so paths with spaces stay intact.
pub(crate) fn split_jvm_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(&nc) = chars.peek() {
                        if nc == '"' || nc == '\\' {
                            cur.push(chars.next().unwrap());
                            continue;
                        }
                    }
                    cur.push(c);
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c.is_whitespace() {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                } else if c == '"' || c == '\'' {
                    quote = Some(c);
                } else {
                    cur.push(c);
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
#[derive(Clone, Debug)]
pub enum LaunchTarget {
    Server(String, u16),
}

#[allow(dead_code)]
pub fn build_args(
    child: &mojang::VersionJson,
    parents: &[mojang::VersionJson],
    profile: &Profile,
    account: &Account,
    settings: &store::Settings,
    target: Option<&LaunchTarget>,
) -> Result<Vec<String>, String> {
    build_args_with_extra(child, parents, profile, account, settings, target, &[])
}

fn compose_jvm_prefix_with_opts(
    heap_mb: u32,
    tier: crate::perf::Tier,
    java_major: u32,
    opts: crate::perf::JvmTuneOpts,
    user_args: &str,
) -> Vec<String> {
    let mut out = crate::perf::jvm_flags_custom(heap_mb, tier, java_major, opts);
    if !user_args.is_empty() {
        out.extend(split_jvm_args(user_args));
    }
    out
}

#[cfg(test)]
fn compose_jvm_prefix(
    heap_mb: u32,
    tier: crate::perf::Tier,
    java_major: u32,
    user_args: &str,
) -> Vec<String> {
    compose_jvm_prefix_with_opts(
        heap_mb,
        tier,
        java_major,
        crate::perf::JvmTuneOpts::default(),
        user_args,
    )
}

fn read_log_sample_for_renderer(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: u64 = 256 * 1024;
    let Ok(mut f) = fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len <= CHUNK * 2 {
        let mut buf = Vec::with_capacity(len as usize);
        let _ = f.take(CHUNK * 2).read_to_end(&mut buf);
        return String::from_utf8_lossy(&buf).into_owned();
    }
    let mut head = Vec::with_capacity(CHUNK as usize);
    let _ = (&mut f).take(CHUNK).read_to_end(&mut head);
    let mut tail = Vec::with_capacity(CHUNK as usize);
    if f.seek(SeekFrom::Start(len - CHUNK)).is_ok() {
        let _ = f.take(CHUNK).read_to_end(&mut tail);
    }
    let mut combined = String::from_utf8_lossy(&head).into_owned();
    combined.push('\n');
    combined.push_str(&String::from_utf8_lossy(&tail));
    combined
}

pub fn build_args_with_extra(
    child: &mojang::VersionJson,
    parents: &[mojang::VersionJson],
    profile: &Profile,
    account: &Account,
    settings: &store::Settings,
    target: Option<&LaunchTarget>,
    extra_jvm: &[String],
) -> Result<Vec<String>, String> {
    build_args_with_extra_and_auth(child, parents, profile, account, settings, target, extra_jvm, None)
}

pub fn build_args_with_extra_and_auth(
    child: &mojang::VersionJson,
    parents: &[mojang::VersionJson],
    profile: &Profile,
    account: &Account,
    settings: &store::Settings,
    target: Option<&LaunchTarget>,
    extra_jvm: &[String],
    msa_creds: Option<(&str, &str)>,
) -> Result<Vec<String>, String> {
    let mut chain_all = vec![child.clone()];
    chain_all.extend(parents.iter().cloned());
    let libs = mojang::merged_libraries(&chain_all);
    let root = store::root();
    let mut cp: Vec<String> = Vec::new();
    for lib in &libs {
        if !mojang::rules_allow(&lib.rules) {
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
        if let Some(rel) = mojang::lib_rel_path(lib) {
            cp.push(
                root.join("libraries")
                    .join(rel)
                    .to_string_lossy()
                    .to_string(),
            );
        }
    }
    let vdir = root.join("versions").join(&profile.version_id);
    for vj in &chain_all {
        if vj
            .downloads
            .as_ref()
            .and_then(|d| d.client.as_ref())
            .is_none()
        {
            continue;
        }
        let in_profile = vdir.join(format!("{}.jar", vj.id));
        let in_own = root
            .join("versions")
            .join(&vj.id)
            .join(format!("{}.jar", vj.id));
        if in_profile.exists() {
            cp.push(in_profile.to_string_lossy().to_string());
        } else if in_own.exists() {
            cp.push(in_own.to_string_lossy().to_string());
        }
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = cp.join(sep);
    let natives_dir = vdir.join("natives");
    let instance = store::game_dir_for_profile(&profile.id, settings);
    /* Loader JSON (Fabric/Quilt/Forge/NeoForge) thường KHÔNG có assets/assetIndex
       - phải tìm trong toàn bộ chain (child -> parents), cùng nguồn với lúc tải
       asset index ở mojang.rs. Nếu chỉ đọc child, profile modded chạy với
       "--assetIndex legacy" -> thiếu tài nguyên. */
    let assets_name = chain_all
        .iter()
        .find_map(|v| {
            v.assets
                .clone()
                .or_else(|| v.asset_index.as_ref().map(|a| a.id.clone()))
        })
        .unwrap_or_else(|| "legacy".into());
    let mut map = BTreeMap::new();
    map.insert(
        "natives_directory".into(),
        natives_dir.to_string_lossy().to_string(),
    );
    map.insert("launcher_name".into(), "RimeLauncher".into());
    map.insert("launcher_version".into(), env!("CARGO_PKG_VERSION").into());
    map.insert("classpath".into(), classpath.clone());
    map.insert("classpath_separator".into(), sep.into());
    map.insert(
        "library_directory".into(),
        root.join("libraries").to_string_lossy().to_string(),
    );
    let safe_player_name = crate::auth::validate_player_name(&account.name)?;
    map.insert("auth_player_name".into(), safe_player_name);
    map.insert("version_name".into(), profile.version_id.clone());
    map.insert(
        "game_directory".into(),
        instance.to_string_lossy().to_string(),
    );
    map.insert(
        "assets_root".into(),
        root.join("assets").to_string_lossy().to_string(),
    );
    map.insert("assets_index_name".into(), assets_name);
    let (mc_access_token, user_type, auth_xuid) = match msa_creds {
        Some((tok, xuid)) => (tok.to_string(), "msa".to_string(), xuid.to_string()),
        None => ("0".to_string(), "legacy".to_string(), String::new()),
    };
    map.insert("auth_uuid".into(), account.uuid.clone());
    map.insert("auth_access_token".into(), mc_access_token);
    map.insert("user_type".into(), user_type);
    map.insert(
        "version_type".into(),
        child.kind.clone().unwrap_or_else(|| "release".into()),
    );
    map.insert("user_properties".into(), "{}".into());
    map.insert("clientid".into(), String::new());
    map.insert("auth_xuid".into(), auth_xuid);
    let mut jvm_vals: Vec<mojang::ArgVal> = Vec::new();
    let mut game_vals: Vec<mojang::ArgVal> = Vec::new();
    for vj in chain_all.iter().rev() {
        if let Some(a) = &vj.arguments {
            jvm_vals.extend(a.jvm.iter().cloned());
            game_vals.extend(a.game.iter().cloned());
        }
    }
    let hw = crate::perf::probe();
    let java_major = java::required_major(child, parents);
    let heap_mb = if settings.ram_auto {
        crate::perf::recommended_heap_mb(hw.ram_gb)
    } else {
        let max_ram = store::max_ram_gb() as f64;
        let raw_ram = if settings.ram_gb.is_finite() {
            settings.ram_gb
        } else {
            4.0
        };
        (raw_ram.clamp(1.0, max_ram) * 1024.0) as u32
    };
    let mut args: Vec<String> = if settings.perf_jvm {
        compose_jvm_prefix_with_opts(
            heap_mb,
            hw.tier,
            java_major,
            crate::perf::JvmTuneOpts::from_settings(settings),
            &settings.jvm_args,
        )
    } else {
        let mut base = vec![format!("-Xmx{heap_mb}M")];
        if !settings.jvm_args.is_empty() {
            base.extend(split_jvm_args(&settings.jvm_args));
        }
        base
    };
    let mut has_cp = false;
    let mut has_native_path = false;
    for v in &jvm_vals {
        match v {
            mojang::ArgVal::S(s) => {
                let out = subst_all(s, &map);
                if out.trim() == "-cp" {
                    has_cp = true;
                }
                if out.starts_with("-Djava.library.path") {
                    has_native_path = true;
                }
                args.push(out);
            }
            mojang::ArgVal::Rule { rules, value } => {
                if mojang::rules_allow(&Some(rules.clone())) {
                    for s in value.to_strings() {
                        let out = subst_all(&s, &map);
                        if out.trim() == "-cp" {
                            has_cp = true;
                        }
                        if out.starts_with("-Djava.library.path") {
                            has_native_path = true;
                        }
                        args.push(out);
                    }
                }
            }
        }
    }
    /* macOS: GLFW / LWJGL MUST run on thread 0. Modern Mojang JSONs include
       -XstartOnFirstThread via os=osx rule, but legacy versions (1.8.9-1.12.2)
       and some loader profiles omit it - inject it so macOS never crashes. */
    #[cfg(target_os = "macos")]
    {
        if !args.iter().any(|a| a == "-XstartOnFirstThread") {
            args.push("-XstartOnFirstThread".into());
        }
        if !args.iter().any(|a| a.starts_with("-Xdock:name=")) {
            args.push(format!("-Xdock:name=Minecraft {}", profile.mc_version));
        }
    }
    if !has_native_path {
        args.push(format!(
            "-Djava.library.path={}",
            natives_dir.to_string_lossy()
        ));
    }
    if !has_cp {
        args.push("-cp".into());
        args.push(classpath.clone());
    }
    for extra in extra_jvm {
        if !extra.is_empty() {
            args.insert(1, extra.clone());
        }
    }
    args.push(child.main_class.clone());
    for v in &game_vals {
        match v {
            mojang::ArgVal::S(s) => args.push(subst_all(s, &map)),
            mojang::ArgVal::Rule { rules, value } => {
                if mojang::rules_allow(&Some(rules.clone())) {
                    for s in value.to_strings() {
                        args.push(subst_all(&s, &map));
                    }
                }
            }
        }
    }
    if game_vals.is_empty() {
        let legacy = chain_all
            .iter()
            .find_map(|vj| vj.legacy_args.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_default();
        for s in legacy.split_whitespace() {
            args.push(subst_all(s, &map));
        }
    }
    match (&settings.resolution, settings.fullscreen) {
        (_, true) => args.push("--fullscreen".into()),
        (Some((w, h)), false) => {
            args.push("--width".into());
            args.push(w.to_string());
            args.push("--height".into());
            args.push(h.to_string());
        }
        _ => {}
    }
    /* Direct join: Minecraft 1.20.2+ supports --quickPlayMultiplayer. */
    if let Some(LaunchTarget::Server(host, port)) = target {
        crate::servers::validate_server_host(host)?;
        let addr = format!("{host}:{port}");
        args.push("--quickPlayMultiplayer".into());
        args.push(addr);
        args.push("--server".into());
        args.push(host.clone());
        args.push("--port".into());
        args.push(port.to_string());
    }
    Ok(args)
}
pub async fn launch_profile(
    app: tauri::AppHandle,
    profile: Profile,
    target: Option<LaunchTarget>,
    install_guard: crate::FlagGuard,
) -> Result<(), String> {
    let settings = store::Settings::load();
    let accounts = store::load_accounts();
    let account: Account = settings
        .active_account
        .as_ref()
        .and_then(|id| accounts.iter().find(|a| &a.id == id).cloned())
        .or_else(|| accounts.first().cloned())
        .ok_or("No account signed in")?;
    let (child, parents) = mojang::resolve_chain(&profile.version_id).await?;
    mojang::ensure_version_installed(&app, &profile.version_id).await?;
    let major = java::required_major(&child, &parents);
    let custom_java = settings.java_path.trim();
    let java_bin = if !custom_java.is_empty() {
        let p = std::path::PathBuf::from(custom_java);
        if !p.is_file() {
            return Err(format!("Custom Java binary not found: {}", p.display()));
        }
        p
    } else {
        java::ensure_java(&app, major).await?
    };
    // Release install lock once version/Java files are ready so spawning/running doesn't block UI queries.
    drop(install_guard);
    let instance = store::game_dir_for_profile(&profile.id, &settings);
    fs::create_dir_all(&instance).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance.join("mods")).map_err(|e| e.to_string())?;
    let mut extra_jvm = Vec::new();
    if let Ok(Some(agent_arg)) =
        crate::skins::prepare_skin_agent(&account, &instance, &settings, &profile.mc_version).await
    {
        extra_jvm.push(agent_arg);
    }
    let msa_creds = if account.kind == "msa" {
        Some(crate::auth::ensure_fresh_msa_token(&account.id).await?)
    } else {
        None
    };
    let args = build_args_with_extra_and_auth(
        &child,
        &parents,
        &profile,
        &account,
        &settings,
        target.as_ref(),
        &extra_jvm,
        msa_creds.as_ref().map(|(t, x)| (t.as_str(), x.as_str())),
    )?;
    store::emit_progress(&app, "launch", 0, 1, "Starting Minecraft…");
    let log_path = store::root()
        .join("logs")
        .join(format!("game-{}.log", store::safe_profile_dir_name(&profile.id)));
    let log_file = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;
    let hw_profile = crate::perf::probe();
    let needs_mc_options_tune = settings.perf_mc_options
        && if settings.isolate_profiles {
            !settings
                .perf_mc_options_applied_profiles
                .iter()
                .any(|p| p == &profile.id)
        } else {
            !settings.perf_mc_options_applied
        };
    if needs_mc_options_tune {
        let opts_path = instance.join("options.txt");
        let current = crate::mc_options::read_options_at(&opts_path);
        let tuned = crate::perf::perf_options(&current, hw_profile.tier);
        if crate::mc_options::apply_cpu_options_at(&opts_path, &tuned).is_ok() {
            let prof_id = profile.id.clone();
            let isolated = settings.isolate_profiles;
            store::Settings::update(|s| {
                if isolated {
                    if !s.perf_mc_options_applied_profiles.iter().any(|p| p == &prof_id) {
                        s.perf_mc_options_applied_profiles.push(prof_id);
                    }
                } else {
                    s.perf_mc_options_applied = true;
                }
            });
        }
    }
    let known_renderer = crate::perf::renderer_from_saved(settings.last_renderer.as_deref());
    let mut game_cmd = std::process::Command::new(&java_bin);
    game_cmd
        .args(&args)
        .env_remove("LIBGL_ALWAYS_SOFTWARE")
        .env_remove("GDK_BACKEND")
        .env_remove("WEBKIT_DISABLE_DMABUF_RENDERER")
        .current_dir(&instance)
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    if settings.perf_gpu_env {
        game_cmd.envs(crate::perf::gpu_env_custom(
            &hw_profile.gpu_vendors,
            known_renderer,
            std::env::consts::OS,
            settings.perf_glthread,
            settings.perf_shader_cache_gb,
            &settings.perf_prime_mode,
        ));
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_some() {
        game_cmd
            .env_remove("LD_LIBRARY_PATH")
            .env_remove("APPDIR")
            .env_remove("APPIMAGE")
            .env_remove("GDK_PIXBUF_MODULE_FILE")
            .env_remove("GDK_PIXBUF_MODULEDIR")
            .env_remove("GIO_MODULE_DIR")
            .env_remove("GSETTINGS_SCHEMA_DIR");
    }
    /* Windows: không bật cửa sổ console đen cho java.exe */
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        game_cmd.creation_flags(0x0800_0000);
    }
    if settings.perf_win_gpu_pref {
        let _ = crate::perf::win_gpu_pref_apply(&java_bin.to_string_lossy());
    }
    let perf_priority = settings.perf_priority;
    let minimize_on_launch = settings
        .perf_on_launch
        .trim()
        .eq_ignore_ascii_case("minimize");
    crate::bridge::reset_for_launch(&profile.name, &profile.mc_version, &profile.loader);
    let mut child_proc = game_cmd
        .spawn()
        .map_err(|e| format!("Failed to launch java: {e}"))?;
    if perf_priority {
        crate::perf::set_launcher_background(true);
    }
    if minimize_on_launch {
        use tauri::Manager as _;
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.minimize();
        }
    }
    let game_pid = child_proc.id();
    crate::track_pid(game_pid);
    crate::set_minecraft_running(true);
    let _ = app.emit(
        "launch-started",
        serde_json::json!({ "pid": game_pid, "profile": profile.name.clone() }),
    );
    crate::discord::set_playing(
        profile.mc_version.clone(),
        profile.loader.clone(),
        target.is_some(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let status = child_proc.wait();
        crate::untrack_pid(game_pid);
        let all_stopped = crate::game_pids().is_empty();
        if all_stopped {
            crate::set_minecraft_running(false);
            crate::bridge::finalize_session(&app);
            if perf_priority {
                crate::perf::set_launcher_background(false);
            }
            if minimize_on_launch {
                use tauri::Manager as _;
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
            crate::discord::set_idle();
        }
        let sample = read_log_sample_for_renderer(&log_path);
        match crate::perf::detect_renderer(&sample) {
            crate::perf::Renderer::Software => {
                store::Settings::update(|s| {
                    s.last_renderer = Some("software".into());
                });
            }
            crate::perf::Renderer::Hardware => {
                store::Settings::update(|s| {
                    s.last_renderer = Some("hardware".into());
                });
            }
            crate::perf::Renderer::Unknown => {}
        }
        /* UI lắng nghe "launch-exit" để đổi nút Running -> Play ngay lập tức
           (poll fallback vẫn chạy sau 10s nếu event bị bỏ sót). */
        let _ = app.emit("launch-exit", serde_json::json!({ "profile": profile.name.clone() }));
        if let Ok(status) = status {
            if !status.success() {
                let _ = app.emit("game-crash", serde_json::json!({
                    "profile": profile.name,
                    "log": log_path.to_string_lossy(),
                    "code": status.code()
                }));
            }
        }
        store::emit_progress(&app, "done", 1, 1, "Ready");
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subst_all_is_single_pass_and_blocks_recursive_expansion() {
        let mut map = BTreeMap::new();
        map.insert("auth_player_name".to_string(), "${classpath}".to_string());
        map.insert("classpath".to_string(), "/secret/internal/jar".to_string());
        assert_eq!(
            subst_all("--username=${auth_player_name}", &map),
            "--username=${classpath}"
        );
    }

    #[test]
    fn split_jvm_args_preserves_quoted_paths_with_spaces() {
        let raw = r#"-XX:+UseG1GC "-Djava.io.tmpdir=/home/user/My Games/tmp" '-Dfoo=bar baz'"#;
        assert_eq!(
            split_jvm_args(raw),
            vec![
                "-XX:+UseG1GC",
                "-Djava.io.tmpdir=/home/user/My Games/tmp",
                "-Dfoo=bar baz",
            ]
        );
    }

    #[test]
    fn auto_flags_precede_user_jvm_args_so_user_wins() {
        let args = compose_jvm_prefix(
            2048,
            crate::perf::Tier::Low,
            25,
            "-Xmx8G -XX:MaxGCPauseMillis=200",
        );
        let xmx: Vec<_> = args.iter().filter(|a| a.starts_with("-Xmx")).collect();
        assert_eq!(xmx.len(), 2);
        assert_eq!(xmx[1], &"-Xmx8G".to_string(), "user -Xmx must come last");
        let pause: Vec<_> = args.iter().filter(|a| a.contains("MaxGCPauseMillis")).collect();
        assert_eq!(pause[1], &"-XX:MaxGCPauseMillis=200".to_string());
    }
}
