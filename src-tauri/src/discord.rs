//! Lightweight, zero-dependency Discord Rich Presence (local IPC) client.
//!
//! Speaks Discord's local IPC wire format (`[op:u32 LE][len:u32 LE][json]`) over:
//! - Unix domain sockets on Linux & macOS (native, Flatpak, Snap paths)
//! - Named pipes (`\\.\pipe\discord-ipc-0..9`) on Windows
//!
//! Privacy-by-design: never transmits usernames, UUIDs, server IPs/domains,
//! mod counts/lists, file paths, or idle profile selections.
//!
//! All socket I/O is best-effort and runs off the UI thread with short timeouts
//! so a closed or unresponsive Discord client never delays launching Minecraft.

use crate::store::Settings;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Public Discord Application ID for RimeLauncher.
/// Once the author creates one public Discord Application at
/// `https://discord.com/developers/applications` and pastes its numeric
/// Application ID here (with uploaded assets `rimelauncher`, `vanilla`,
/// `fabric`, `forge`, `neoforge`, `quilt`), all users get Rich Presence
/// automatically with zero login or OAuth required.
/// Can also be overridden via `RIME_DISCORD_APP_ID` or `settings.discord_app_id`.
const DEFAULT_APP_ID: &str = "1572111097584947352";

const LARGE_IMAGE_KEY: &str = "rimelauncher";
const DISCORD_INVITE_URL: &str = "https://discord.com/invite/ZSZ3AWZhTj";
const INSTALL_URL: &str = "https://rimelauncher.vercel.app";

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

const MAX_FRAME_BYTES: usize = 64 * 1024;
const MAX_SKIP_FRAMES: usize = 4;
const RECONNECT_INTERVAL_SECS: u64 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ActivityMode {
    Idle {
        since: u64,
    },
    Playing {
        mc_version: String,
        loader: String,
        multiplayer: bool,
        started_at: u64,
    },
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct DiscordStatus {
    pub enabled: bool,
    pub connected: bool,
    pub app_id_configured: bool,
    pub last_error: Option<String>,
}

struct RpcState {
    mode: ActivityMode,
    idle_since: Option<u64>,
    connected: bool,
    active_app_id: Option<String>,
    last_error: Option<String>,
    stream: Option<IpcStream>,
}

impl RpcState {
    const fn new() -> Self {
        Self {
            mode: ActivityMode::Idle { since: 0 },
            idle_since: None,
            connected: false,
            active_app_id: None,
            last_error: None,
            stream: None,
        }
    }
}

static STATUS_SNAPSHOT: Mutex<(bool, Option<String>)> = Mutex::new((false, None));
static WORKER_TX: OnceLock<Sender<RpcCmd>> = OnceLock::new();

enum RpcCmd {
    SyncSettings(Settings),
    SetIdle,
    SetPlaying {
        mc_version: String,
        loader: String,
        multiplayer: bool,
    },
}

fn sync_snapshot(st: &RpcState) {
    if let Ok(mut snap) = STATUS_SNAPSHOT.lock() {
        *snap = (st.connected, st.last_error.clone());
    }
}

/// Validate a Discord snowflake Application ID (17-22 ASCII digits).
pub fn validate_app_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if (17..=22).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn resolve_app_id(settings: &Settings) -> Option<String> {
    std::env::var("RIME_DISCORD_APP_ID")
        .ok()
        .and_then(|v| validate_app_id(&v))
        .or_else(|| validate_app_id(&settings.discord_app_id))
        .or_else(|| validate_app_id(DEFAULT_APP_ID))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn loader_display(loader: &str) -> &'static str {
    match loader {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        _ => "Vanilla",
    }
}

/// Map a platform/loader identifier to its Discord Art Asset key.
pub fn loader_asset_key(loader: &str) -> &'static str {
    match loader {
        "fabric" => "fabric",
        "quilt" => "quilt",
        "forge" => "forge",
        "neoforge" => "neoforge",
        _ => "vanilla",
    }
}

/// Format `(details, state, large_text)` for Discord Rich Presence as a single concise English line.
pub fn format_presence(
    _lang: &str,
    playing: bool,
    mc_version: Option<&str>,
    loader: Option<&str>,
    _multiplayer: bool,
) -> (String, String, String) {
    if playing {
        if let Some(mc) = mc_version {
            let ld = loader_display(loader.unwrap_or("vanilla"));
            let details = if ld == "Vanilla" {
                format!("Playing Minecraft {mc}")
            } else {
                format!("Playing Minecraft {mc} ({ld})")
            };
            return (details, String::new(), "RimeLauncher".into());
        }
    }

    (
        "Active in RimeLauncher".into(),
        String::new(),
        "RimeLauncher".into(),
    )
}

fn build_activity_payload(
    details: &str,
    state_text: &str,
    large_text: &str,
    small_asset: Option<(&str, &str)>,
    start_ts: u64,
) -> serde_json::Value {
    let mut assets = serde_json::json!({
        "large_image": LARGE_IMAGE_KEY,
        "large_text": large_text
    });
    if let Some((small_key, small_text)) = small_asset {
        assets["small_image"] = serde_json::json!(small_key);
        assets["small_text"] = serde_json::json!(small_text);
    }

    let mut payload = serde_json::json!({
        "type": 0,
        "details": details,
        "timestamps": {
            "start": start_ts
        },
        "assets": assets,
        "buttons": [
            { "label": "Join Discord", "url": DISCORD_INVITE_URL },
            { "label": "Install RimeLauncher", "url": INSTALL_URL }
        ]
    });
    if !state_text.is_empty() {
        payload["state"] = serde_json::json!(state_text);
    }
    payload
}

// ipc transport

#[cfg(unix)]
struct IpcStream(std::os::unix::net::UnixStream);

#[cfg(unix)]
impl IpcStream {
    fn connect() -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        use std::os::unix::net::UnixStream;
        use std::path::PathBuf;

        extern "C" {
            fn getuid() -> u32;
        }
        let my_uid = unsafe { getuid() };

        let mut dirs: Vec<PathBuf> = Vec::new();
        for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
            if let Ok(v) = std::env::var(key) {
                if !v.is_empty() {
                    let p = PathBuf::from(&v);
                    dirs.push(p.clone());
                    dirs.push(p.join("app").join("com.discordapp.Discord"));
                    dirs.push(p.join("snap.discord"));
                }
            }
        }
        dirs.push(PathBuf::from("/tmp"));

        for base in dirs {
            for i in 0..10 {
                let sock = base.join(format!("discord-ipc-{i}"));
                let Ok(meta) = std::fs::symlink_metadata(&sock) else {
                    continue;
                };
                if meta.file_type().is_symlink() || meta.uid() != my_uid {
                    continue;
                }
                if let Ok(s) = UnixStream::connect(&sock) {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
                    return Some(Self(s));
                }
            }
        }
        None
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.0.write_all(buf)
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        self.0.read_exact(buf)
    }
}

#[cfg(windows)]
struct IpcStream(std::fs::File);

#[cfg(windows)]
impl IpcStream {
    fn connect() -> Option<Self> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn WaitNamedPipeW(lpNamedPipeName: *const u16, nTimeOut: u32) -> i32;
        }
        for i in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{i}");
            let wide: Vec<u16> = OsStr::new(&path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // Avoid blocking indefinitely on a wedged pipe; only open if ready within 300ms.
            let _ = unsafe { WaitNamedPipeW(wide.as_ptr(), 300) };
            if let Ok(f) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
            {
                return Some(Self(f));
            }
        }
        None
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.0.write_all(buf)
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        self.0.read_exact(buf)
    }
}

fn send_frame(stream: &mut IpcStream, op: u32, payload: &serde_json::Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).map_err(std::io::Error::other)?;
    let mut header = [0u8; 8];
    header[0..4].copy_from_slice(&op.to_le_bytes());
    header[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
    stream.write_all(&header)?;
    stream.write_all(&body)
}

fn recv_frame(stream: &mut IpcStream) -> std::io::Result<(u32, serde_json::Value)> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Discord IPC frame too large",
        ));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf)?;
    let val = if buf.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&buf).map_err(std::io::Error::other)?
    };
    Ok((op, val))
}

fn check_ipc_error(op: u32, payload: &serde_json::Value) -> Option<String> {
    if op == OP_CLOSE {
        let code = payload
            .get("code")
            .and_then(|v| v.as_i64())
            .map(|c| format!("code {c}: "))
            .unwrap_or_default();
        let msg = payload
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Discord closed the IPC connection");
        return Some(format!("{code}{msg}"));
    }
    if payload.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
        let data = payload.get("data").unwrap_or(payload);
        let code = data
            .get("code")
            .and_then(|v| v.as_i64())
            .map(|c| format!("code {c}: "))
            .unwrap_or_default();
        let msg = data
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Discord IPC error");
        return Some(format!("{code}{msg}"));
    }
    None
}

fn recv_next_frame(stream: &mut IpcStream) -> std::io::Result<(u32, serde_json::Value)> {
    for _ in 0..MAX_SKIP_FRAMES {
        let (op, val) = recv_frame(stream)?;
        if op == OP_PING {
            let _ = send_frame(stream, OP_PONG, &val);
            continue;
        }
        return Ok((op, val));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "Too many Discord IPC ping frames",
    ))
}

fn ensure_connected(st: &mut RpcState, client_id: &str) -> bool {
    if st.connected && st.stream.is_some() {
        if st.active_app_id.as_deref() == Some(client_id) {
            return true;
        }
        clear_and_close(st);
    }
    st.stream = None;
    st.connected = false;
    st.active_app_id = None;

    let Some(mut stream) = IpcStream::connect() else {
        st.last_error = Some("Discord client is not running".into());
        return false;
    };
    let hs = serde_json::json!({ "v": 1, "client_id": client_id });
    if let Err(e) = send_frame(&mut stream, OP_HANDSHAKE, &hs) {
        st.last_error = Some(format!("Discord handshake write failed: {e}"));
        return false;
    }
    let (op, val) = match recv_next_frame(&mut stream) {
        Ok(frame) => frame,
        Err(e) => {
            st.last_error = Some(format!("Discord handshake read failed: {e}"));
            return false;
        }
    };
    if let Some(err) = check_ipc_error(op, &val) {
        st.last_error = Some(err);
        return false;
    }
    if op != OP_FRAME || val.get("evt").and_then(|v| v.as_str()) != Some("READY") {
        st.last_error = Some("Discord did not return READY during handshake".into());
        return false;
    }

    st.stream = Some(stream);
    st.connected = true;
    st.active_app_id = Some(client_id.to_string());
    st.last_error = None;
    true
}

fn send_set_activity(
    stream: &mut IpcStream,
    activity: serde_json::Value,
) -> Result<(u32, serde_json::Value), String> {
    let frame = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity
        },
        "nonce": format!("rime-{}", now_secs())
    });
    send_frame(stream, OP_FRAME, &frame).map_err(|e| format!("Discord IPC write failed: {e}"))?;
    recv_next_frame(stream).map_err(|e| format!("Discord IPC read failed: {e}"))
}

fn push_activity(st: &mut RpcState, settings: &Settings) {
    if !settings.discord_rpc {
        clear_and_close(st);
        st.last_error = None;
        sync_snapshot(st);
        return;
    }
    let Some(client_id) = resolve_app_id(settings) else {
        clear_and_close(st);
        st.last_error = Some("No Discord Application ID configured".into());
        sync_snapshot(st);
        return;
    };
    if !ensure_connected(st, &client_id) {
        sync_snapshot(st);
        return;
    }

    let idle_ts = *st.idle_since.get_or_insert_with(now_secs);

    let (details, state_text, large_text, small_asset, start_ts) = match &st.mode {
        ActivityMode::Idle { since } => {
            let ts = if *since > 0 { *since } else { idle_ts };
            let (d, s, lt) = format_presence(&settings.language, false, None, None, false);
            (d, s, lt, None, ts)
        }
        ActivityMode::Playing {
            mc_version,
            loader,
            multiplayer,
            started_at,
        } => {
            let (d, s, lt) = format_presence(
                &settings.language,
                true,
                Some(mc_version),
                Some(loader),
                *multiplayer,
            );
            let small = Some((loader_asset_key(loader), loader_display(loader)));
            (d, s, lt, small, *started_at)
        }
    };

    let activity = build_activity_payload(
        &details,
        &state_text,
        &large_text,
        small_asset,
        start_ts,
    );

    let err_msg = match st.stream.as_mut() {
        Some(stream) => match send_set_activity(stream, activity) {
            Ok((op, val)) => check_ipc_error(op, &val),
            Err(e) => Some(e),
        },
        None => Some("Discord IPC stream unavailable".into()),
    };

    if let Some(err) = err_msg {
        eprintln!("[discord-rpc] {err}");
        st.stream = None;
        st.connected = false;
        st.active_app_id = None;
        st.last_error = Some(err);
    } else {
        st.last_error = None;
    }
    sync_snapshot(st);
}

fn clear_and_close(st: &mut RpcState) {
    if let Some(mut stream) = st.stream.take() {
        let clear = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": serde_json::Value::Null },
            "nonce": format!("rime-clear-{}", now_secs())
        });
        let _ = send_frame(&mut stream, OP_FRAME, &clear);
        let _ = send_frame(&mut stream, OP_CLOSE, &serde_json::json!({}));
    }
    st.connected = false;
    st.active_app_id = None;
    sync_snapshot(st);
}

// public api

#[tauri::command]
pub fn get_discord_status() -> DiscordStatus {
    let settings = Settings::load();
    let app_id_configured = resolve_app_id(&settings).is_some();
    let (connected, last_error) = match STATUS_SNAPSHOT.lock() {
        Ok(snap) => snap.clone(),
        Err(_) => (false, Some("Discord state lock poisoned".into())),
    };
    DiscordStatus {
        enabled: settings.discord_rpc,
        connected,
        app_id_configured,
        last_error,
    }
}

fn ensure_worker() -> &'static Sender<RpcCmd> {
    WORKER_TX.get_or_init(|| {
        let (tx, rx): (Sender<RpcCmd>, Receiver<RpcCmd>) = mpsc::channel();
        std::thread::Builder::new()
            .name("rime-discord-rpc".into())
            .spawn(move || run_worker(rx))
            .expect("spawn discord rpc worker");
        tx
    })
}

fn run_worker(rx: Receiver<RpcCmd>) {
    let mut st = RpcState::new();
    let tick = Duration::from_secs(RECONNECT_INTERVAL_SECS);
    loop {
        match rx.recv_timeout(tick) {
            Ok(cmd) => {
                // Drain any queued commands in strict FIFO order before pushing.
                let mut latest_settings: Option<Settings> = None;
                let apply_cmd = |c: RpcCmd, st: &mut RpcState, ls: &mut Option<Settings>| match c {
                    RpcCmd::SyncSettings(s) => {
                        *ls = Some(s);
                    }
                    RpcCmd::SetIdle => {
                        let ts = now_secs();
                        st.idle_since = Some(ts);
                        st.mode = ActivityMode::Idle { since: ts };
                    }
                    RpcCmd::SetPlaying {
                        mc_version,
                        loader,
                        multiplayer,
                    } => {
                        st.mode = ActivityMode::Playing {
                            mc_version,
                            loader,
                            multiplayer,
                            started_at: now_secs(),
                        };
                    }
                };
                apply_cmd(cmd, &mut st, &mut latest_settings);
                while let Ok(more) = rx.try_recv() {
                    apply_cmd(more, &mut st, &mut latest_settings);
                }
                let settings = latest_settings.unwrap_or_else(Settings::load);
                push_activity(&mut st, &settings);
            }
            Err(RecvTimeoutError::Timeout) => {
                let settings = Settings::load();
                if !settings.discord_rpc {
                    if st.connected {
                        clear_and_close(&mut st);
                    }
                    st.last_error = None;
                    sync_snapshot(&st);
                    continue;
                }
                if st.connected {
                    let ping_ok = match st.stream.as_mut() {
                        Some(stream) => {
                            if send_frame(stream, OP_PING, &serde_json::json!({})).is_err() {
                                false
                            } else {
                                match recv_frame(stream) {
                                    Ok((op, _)) => op == OP_PONG || op == OP_FRAME,
                                    Err(_) => false,
                                }
                            }
                        }
                        None => false,
                    };
                    if !ping_ok {
                        st.stream = None;
                        st.connected = false;
                        st.active_app_id = None;
                        push_activity(&mut st, &settings);
                    }
                } else {
                    push_activity(&mut st, &settings);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Start the single ordered Discord IPC worker that handles state updates and reconnects.
pub fn start_monitor() {
    let _ = ensure_worker();
}

pub fn sync_settings(settings: Settings) {
    let _ = ensure_worker().send(RpcCmd::SyncSettings(settings));
}

pub fn set_idle() {
    let _ = ensure_worker().send(RpcCmd::SetIdle);
}

pub fn set_playing(mc_version: String, loader: String, multiplayer: bool) {
    let _ = ensure_worker().send(RpcCmd::SetPlaying {
        mc_version,
        loader,
        multiplayer,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_presence_emits_single_concise_english_line() {
        let (d, s, lt) = format_presence("vi", true, Some("1.21.4"), Some("neoforge"), false);
        assert_eq!(d, "Playing Minecraft 1.21.4 (NeoForge)");
        assert_eq!(s, "");
        assert_eq!(lt, "RimeLauncher");

        let (dv, sv, _) = format_presence("en-US", true, Some("1.21.4"), Some("vanilla"), true);
        assert_eq!(dv, "Playing Minecraft 1.21.4");
        assert_eq!(sv, "");

        let (id_d, id_s, id_lt) = format_presence("vi", false, None, None, false);
        assert_eq!(id_d, "Active in RimeLauncher");
        assert_eq!(id_s, "");
        assert_eq!(id_lt, "RimeLauncher");
    }

    #[test]
    fn loader_asset_key_maps_all_five_platforms() {
        assert_eq!(loader_asset_key("vanilla"), "vanilla");
        assert_eq!(loader_asset_key("fabric"), "fabric");
        assert_eq!(loader_asset_key("forge"), "forge");
        assert_eq!(loader_asset_key("neoforge"), "neoforge");
        assert_eq!(loader_asset_key("quilt"), "quilt");
        assert_eq!(loader_asset_key("unknown"), "vanilla");
    }

    #[test]
    fn build_activity_payload_is_standard_with_optional_small_loader_badge() {
        let playing = build_activity_payload(
            "Minecraft 1.21.4 · Fabric",
            "Chơi mạng",
            "RimeLauncher v0.1.0-beta · Fabric 1.21.4",
            Some(("fabric", "Fabric")),
            1_700_000_000,
        );
        assert_eq!(playing["type"], 0);
        assert_eq!(playing["assets"]["large_image"], LARGE_IMAGE_KEY);
        assert_eq!(playing["assets"]["small_image"], "fabric");
        assert_eq!(playing["assets"]["small_text"], "Fabric");
        assert_eq!(playing["timestamps"]["start"], 1_700_000_000);
        let p_btns = playing["buttons"].as_array().unwrap();
        assert_eq!(p_btns.len(), 2);
        assert_eq!(p_btns[0]["label"], "Join Discord");
        assert_eq!(p_btns[0]["url"], DISCORD_INVITE_URL);
        assert_eq!(p_btns[1]["label"], "Install RimeLauncher");
        assert_eq!(p_btns[1]["url"], INSTALL_URL);
        for b in p_btns {
            assert!(b["label"].as_str().unwrap().len() <= 32);
        }
        assert!(playing.get("status_display_type").is_none());
        assert!(playing["assets"].get("large_url").is_none());

        let idle = build_activity_payload(
            "Đang mở RimeLauncher",
            "Sẵn sàng vào Minecraft",
            "RimeLauncher v0.1.0-beta",
            None,
            1_700_000_000,
        );
        assert_eq!(idle["assets"]["large_image"], LARGE_IMAGE_KEY);
        assert!(idle["assets"].get("small_image").is_none());
        assert!(idle["assets"].get("small_text").is_none());
        let i_btns = idle["buttons"].as_array().unwrap();
        assert_eq!(i_btns.len(), 2);
        assert_eq!(i_btns[0]["label"], "Join Discord");
        assert_eq!(i_btns[1]["label"], "Install RimeLauncher");
    }

    #[test]
    fn privacy_invariants_never_leak_server_user_or_mods() {
        let (d_idle, s_idle, lt_idle) =
            format_presence("vi", false, Some("1.21.4"), Some("fabric"), true);
        let p_idle = build_activity_payload(&d_idle, &s_idle, &lt_idle, None, 100);
        let serialized_idle = p_idle.to_string();
        assert!(!serialized_idle.contains("1.21.4"));
        assert!(!serialized_idle.contains("mod"));

        let (d_mp, s_mp, lt_mp) =
            format_presence("vi", true, Some("1.21.4"), Some("fabric"), true);
        let p_mp =
            build_activity_payload(&d_mp, &s_mp, &lt_mp, Some(("fabric", "Fabric")), 100);
        let serialized_mp = p_mp.to_string();
        assert!(!serialized_mp.contains("hypixel"));
        assert!(!serialized_mp.contains("mod"));
        assert!(!serialized_mp.contains("Steve"));
    }

    #[test]
    fn validate_app_id_accepts_only_discord_snowflakes() {
        assert_eq!(
            validate_app_id(DEFAULT_APP_ID),
            Some("1572111097584947352".to_string())
        );
        assert_eq!(
            validate_app_id(" 1353708941234567890 "),
            Some("1353708941234567890".to_string())
        );
        assert_eq!(
            validate_app_id("12345678901234567"),
            Some("12345678901234567".to_string())
        );
        assert_eq!(validate_app_id(""), None);
        assert_eq!(validate_app_id("12345"), None);
        assert_eq!(validate_app_id("135370894123456789a"), None);
        assert_eq!(validate_app_id("12345678901234567890123"), None);
    }

    #[test]
    fn check_ipc_error_detects_close_and_error_events() {
        let close_payload = serde_json::json!({
            "code": 4000,
            "message": "Invalid Client ID"
        });
        let close_err = check_ipc_error(OP_CLOSE, &close_payload).unwrap();
        assert!(close_err.contains("4000"));
        assert!(close_err.contains("Invalid Client ID"));

        let err_payload = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4004, "message": "Token invalid" }
        });
        let evt_err = check_ipc_error(OP_FRAME, &err_payload).unwrap();
        assert!(evt_err.contains("4004"));
        assert!(evt_err.contains("Token invalid"));

        let ready_payload = serde_json::json!({
            "cmd": "DISPATCH",
            "evt": "READY",
            "data": { "v": 1 }
        });
        assert_eq!(check_ipc_error(OP_FRAME, &ready_payload), None);

        let ok_payload = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "evt": null
        });
        assert_eq!(check_ipc_error(OP_FRAME, &ok_payload), None);
    }
}
