//! Server list + Minecraft Server List Ping (SLP) protocol.
//!
//! Implements the modern (1.7+) status handshake:
//!   C->S  Handshake  (id 0x00) protocolVersion, address, port, nextState=1
//!   C->S  Status Req (id 0x00)
//!   S->C  Status Res (id 0x00) JSON string
//!   C->S  Ping       (id 0x01) long payload
//!   S->C  Pong       (id 0x01) long payload
//!
//! Everything is length-prefixed with VarInts.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
#[cfg(not(windows))]
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use crate::store;

/// Protocol version sent in the handshake. Servers answer status pings
/// regardless of this value, so a recent one is fine.
const PROTOCOL_VERSION: i32 = 767;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const IO_TIMEOUT: Duration = Duration::from_secs(5);

// varint

fn write_varint(buf: &mut Vec<u8>, mut value: i32) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        value = ((value as u32) >> 7) as i32;
        if value != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn read_varint<R: Read>(r: &mut R) -> std::io::Result<i32> {
    let mut result: i32 = 0;
    let mut shift = 0u32;
    loop {
        let mut b = [0u8; 1];
        r.read_exact(&mut b)?;
        let byte = b[0];
        result |= ((byte & 0x7F) as i32) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 35 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "VarInt too long",
            ));
        }
    }
    Ok(result)
}

fn write_string(buf: &mut Vec<u8>, s: &str) {
    write_varint(buf, s.len() as i32);
    buf.extend_from_slice(s.as_bytes());
}

fn read_string<R: Read>(r: &mut R) -> std::io::Result<String> {
    const MAX_SLP_STRING_BYTES: i32 = 512 * 1024;
    let len = read_varint(r)?;
    if !(0..=MAX_SLP_STRING_BYTES).contains(&len) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "bad string length",
        ));
    }
    let mut buf = Vec::with_capacity((len as usize).min(16 * 1024));
    let mut lim = r.take(len as u64);
    let read_n = lim.read_to_end(&mut buf)?;
    if read_n != len as usize {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "truncated SLP string",
        ));
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

/// Wrap a packet body in its VarInt length prefix.
fn frame(body: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    write_varint(&mut out, body.len() as i32);
    out.extend_from_slice(&body);
    out
}

// model

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServerEntry {
    pub id: String,
    pub name: String,
    pub address: String,
    #[serde(default = "d_port")]
    pub port: u16,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub added_at: u64,
    #[serde(default)]
    pub last_played_at: u64,
}

fn d_port() -> u16 {
    25565
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct PingResult {
    pub online: bool,
    pub latency_ms: u64,
    pub players_online: i64,
    pub players_max: i64,
    pub motd: String,
    /// MOTD with legacy `§x` colour codes preserved, so the UI can render
    /// the same colours the vanilla client shows.
    pub motd_raw: String,
    pub version: String,
    pub favicon: String,
    pub error: String,
}

static SERVERS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
const MAX_MOTD_RAW_BYTES: usize = 8192;
const MAX_VERSION_CHARS: usize = 128;

fn servers_path() -> std::path::PathBuf {
    store::root().join("servers.json")
}

fn load_servers_unlocked() -> Vec<ServerEntry> {
    store::read_json::<Vec<ServerEntry>>(&servers_path()).unwrap_or_default()
}

fn save_servers_unlocked(list: &[ServerEntry]) {
    let _ = store::write_json(&servers_path(), &list.to_vec());
}

pub fn load_servers() -> Vec<ServerEntry> {
    let _g = SERVERS_LOCK.lock().ok();
    load_servers_unlocked()
}

#[allow(dead_code)]
pub fn save_servers(list: &[ServerEntry]) {
    let _g = SERVERS_LOCK.lock().ok();
    save_servers_unlocked(list);
}

pub fn mark_server_played(id: &str) {
    let _g = SERVERS_LOCK.lock().ok();
    let mut list = load_servers_unlocked();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut changed = false;
    for s in list.iter_mut() {
        if s.id == id {
            s.last_played_at = now;
            changed = true;
            break;
        }
    }
    if changed {
        save_servers_unlocked(&list);
    }
}


// minecraft servers.dat

/// Decode Java Modified UTF-8 (handles 0xC0 0x80 NUL and CESU-8 surrogate pairs)
/// with lossy fallback so Minecraft `servers.dat` strings with emoji or §-codes never fail.
fn decode_mutf8(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let mut u16s: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 & 0x80 == 0 {
            u16s.push(b0 as u16);
            i += 1;
        } else if (b0 & 0xE0) == 0xC0 && i + 1 < bytes.len() {
            let b1 = bytes[i + 1];
            if b0 == 0xC0 && b1 == 0x80 {
                u16s.push(0);
            } else {
                u16s.push((((b0 & 0x1F) as u16) << 6) | ((b1 & 0x3F) as u16));
            }
            i += 2;
        } else if (b0 & 0xF0) == 0xE0 && i + 2 < bytes.len() {
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            u16s.push(
                (((b0 & 0x0F) as u16) << 12)
                    | (((b1 & 0x3F) as u16) << 6)
                    | ((b2 & 0x3F) as u16),
            );
            i += 3;
        } else {
            return String::from_utf8_lossy(bytes).to_string();
        }
    }
    String::from_utf16_lossy(&u16s)
}

/// Minimal NBT reader - only what `servers.dat` needs (compounds, lists,
/// strings). Avoids pulling a whole NBT crate for three fields.
struct Nbt<'a> { b: &'a [u8], p: usize }
impl<'a> Nbt<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.p.checked_add(n)?;
        if end > self.b.len() { return None; }
        let out = &self.b[self.p..end];
        self.p = end;
        Some(out)
    }
    fn u8(&mut self) -> Option<u8> { self.take(1).and_then(|x| x.first().copied()) }
    fn u16(&mut self) -> Option<u16> {
        let x = self.take(2)?;
        Some(u16::from_be_bytes([x[0], x[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let x = self.take(4)?;
        Some(u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        Some(decode_mutf8(self.take(n)?))
    }
    fn skip(&mut self, tag: u8, depth: usize) -> Option<()> {
        if depth > 12 { return None; }
        match tag {
            1..=6 => { self.take([0,1,2,4,8,4,8][tag as usize])?; }
            7 => { let n = self.u32()? as usize; self.take(n)?; }
            8 => { self.string()?; }
            9 => {
                let t = self.u8()?; let n = self.u32()? as usize;
                if n > 10_000 { return None; }
                for _ in 0..n { self.skip(t, depth + 1)?; }
            }
            10 => { self.compound(depth + 1)?; }
            11 => { let n = (self.u32()? as usize).checked_mul(4)?; self.take(n)?; }
            12 => { let n = (self.u32()? as usize).checked_mul(8)?; self.take(n)?; }
            _ => return None,
        }
        Some(())
    }
    /// payload of a compound: named tags until TAG_End (0)
    fn compound(&mut self, depth: usize) -> Option<()> {
        loop {
            let tag = self.u8()?;
            if tag == 0 { return Some(()); }
            let _name = self.string()?;
            self.skip(tag, depth + 1)?;
        }
    }
    /// parse a list of server compounds, collecting name, ip, icon, acceptTextures, hidden
    fn server_list(&mut self) -> Option<Vec<NbtServerRow>> {
        let elem = self.u8()?;
        let n = self.u32()? as usize;
        if n > 2_000 {
            return None;
        }
        let mut out = Vec::new();
        for _ in 0..n {
            if elem != 10 {
                self.skip(elem, 1)?;
                continue;
            }
            let mut row = NbtServerRow::default();
            loop {
                let tag = self.u8()?;
                if tag == 0 {
                    break;
                }
                let key = self.string()?;
                if tag == 8 {
                    let v = self.string()?;
                    match key.as_str() {
                        "name" => row.name = v,
                        "ip" => row.ip = v,
                        "icon" => row.icon = Some(v),
                        _ => {}
                    }
                } else if tag == 1 {
                    let v = self.u8()?;
                    match key.as_str() {
                        "acceptTextures" => row.accept_textures = Some(v),
                        "hidden" => row.hidden = Some(v),
                        _ => {}
                    }
                } else {
                    self.skip(tag, 1)?;
                }
            }
            if !row.ip.is_empty() {
                out.push(row);
            }
        }
        Some(out)
    }
}

#[derive(Clone, Debug, Default)]
struct NbtServerRow {
    name: String,
    ip: String,
    icon: Option<String>,
    accept_textures: Option<u8>,
    hidden: Option<u8>,
}

/// Parse a `servers.dat` NBT buffer into server compounds, preserving icon & acceptTextures.
fn parse_servers_dat(bytes: &[u8]) -> Result<Vec<NbtServerRow>, String> {
    let mut nbt = Nbt { b: bytes, p: 0 };
    let root = nbt.u8().ok_or("Corrupt servers.dat")?;
    if root != 10 {
        return Err("servers.dat is not a valid NBT compound".into());
    }
    let _root_name = nbt.string().ok_or("Corrupt servers.dat")?;
    let mut found: Vec<NbtServerRow> = Vec::new();
    loop {
        let tag = nbt.u8().ok_or("Corrupt servers.dat")?;
        if tag == 0 {
            break;
        }
        let key = nbt.string().ok_or("Corrupt servers.dat")?;
        if tag == 9 && key == "servers" {
            found = nbt.server_list().unwrap_or_default();
        } else {
            nbt.skip(tag, 1).ok_or("Corrupt servers.dat")?;
        }
    }
    Ok(found)
}

fn serialize_servers_dat(rows: &[NbtServerRow]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    out.push(10); // root compound
    out.extend_from_slice(&0u16.to_be_bytes()); // unnamed root
    out.push(9); // TAG_List
    write_nbt_string_name(&mut out, "servers");
    out.push(10); // list of compounds
    out.extend_from_slice(&(rows.len() as u32).to_be_bytes());
    for row in rows {
        write_nbt_string(&mut out, "name", &row.name);
        write_nbt_string(&mut out, "ip", &row.ip);
        if let Some(icon) = &row.icon {
            if !icon.is_empty() {
                write_nbt_string(&mut out, "icon", icon);
            }
        }
        if let Some(acc) = row.accept_textures {
            out.push(1); // TAG_Byte acceptTextures
            write_nbt_string_name(&mut out, "acceptTextures");
            out.push(acc);
        }
        out.push(1); // TAG_Byte hidden
        write_nbt_string_name(&mut out, "hidden");
        out.push(row.hidden.unwrap_or(0));
        out.push(0); // end server compound
    }
    out.push(0); // end root compound
    out
}

/// Import servers from Minecraft's `servers.dat`.
/// Existing entries with the same address:port are kept (not duplicated).
#[tauri::command]
pub fn import_minecraft_servers() -> Result<Vec<ServerEntry>, String> {
    let path = store::active_game_dir().join("servers.dat");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read servers.dat: {e}"))?;
    let found = parse_servers_dat(&bytes)?;

    let _g = SERVERS_LOCK.lock().ok();
    let mut list = load_servers_unlocked();
    let mut imported = Vec::new();
    for row in found {
        let (addr, port) = split_address(&row.ip, 25565);
        if addr.is_empty() || validate_server_host(&addr).is_err() {
            continue;
        }
        if list
            .iter()
            .any(|s| s.address.eq_ignore_ascii_case(&addr) && s.port == port)
        {
            continue;
        }
        let id = format!(
            "mc-{}-{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            store::next_seq(),
            imported.len()
        );
        let clean_name: String = row.name.trim().chars().take(128).collect();
        let entry = ServerEntry {
            id,
            name: if clean_name.is_empty() {
                addr.clone()
            } else {
                clean_name
            },
            address: addr,
            port,
            favorite: false,
            added_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            last_played_at: 0,
        };
        list.push(entry.clone());
        imported.push(entry);
    }
    save_servers_unlocked(&list);
    Ok(imported)
}

/// Automatic 2-way sync at startup (gracefully handles missing servers.dat).
#[tauri::command]
pub fn sync_minecraft_servers() -> Result<(usize, usize), String> {
    let imported = import_minecraft_servers()?.len();
    let total = export_minecraft_servers()?;
    Ok((imported, total))
}

fn write_nbt_string(out: &mut Vec<u8>, key: &str, value: &str) {
    let Ok(klen) = u16::try_from(key.len()) else {
        return;
    };
    let val_bytes = if value.len() <= u16::MAX as usize {
        value.as_bytes()
    } else if key == "icon" {
        // Skip oversized base64 icons (>65 KiB) rather than truncating u16 length & corrupting servers.dat
        return;
    } else {
        let mut end = u16::MAX as usize;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        &value.as_bytes()[..end]
    };
    out.push(8); // TAG_String
    out.extend_from_slice(&klen.to_be_bytes());
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(&(val_bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(val_bytes);
}

/// Export launcher server list back into `servers.dat`, preserving Minecraft's
/// cached `icon`, `acceptTextures`, and `hidden` flags per server.
#[tauri::command]
pub fn export_minecraft_servers() -> Result<usize, String> {
    let list = load_servers();
    if crate::minecraft_running() {
        return Ok(list.len());
    }
    let path = store::active_game_dir().join("servers.dat");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut existing_meta: std::collections::BTreeMap<(String, u16), NbtServerRow> =
        std::collections::BTreeMap::new();
    if path.exists() {
        let bytes = std::fs::read(&path).map_err(|e| format!("Could not read existing servers.dat: {e}"))?;
        if !bytes.is_empty() {
            let rows = parse_servers_dat(&bytes)?;
            for r in rows {
                let (h, p) = split_address(&r.ip, 25565);
                if !h.is_empty() {
                    existing_meta.insert((h.to_ascii_lowercase(), p), r);
                }
            }
        }
    }
    let rows: Vec<NbtServerRow> = list
        .iter()
        .map(|s| {
            let host_fmt = if s.address.contains(':') && !s.address.starts_with('[') {
                format!("[{}]", s.address)
            } else {
                s.address.clone()
            };
            let ip = if s.port == 25565 {
                host_fmt
            } else {
                format!("{host_fmt}:{}", s.port)
            };
            let prev = existing_meta.get(&(s.address.to_ascii_lowercase(), s.port));
            NbtServerRow {
                name: s.name.clone(),
                ip,
                icon: prev.and_then(|p| p.icon.clone()),
                accept_textures: prev.and_then(|p| p.accept_textures),
                hidden: prev.and_then(|p| p.hidden),
            }
        })
        .collect();
    let out = serialize_servers_dat(&rows);
    store::write_bytes_atomic(&path, &out)
        .map_err(|e| format!("Could not write servers.dat: {e}"))?;
    Ok(list.len())
}

fn write_nbt_string_name(out: &mut Vec<u8>, key: &str) {
    out.extend_from_slice(&(key.len() as u16).to_be_bytes());
    out.extend_from_slice(key.as_bytes());
}

// motd

/// Named chat colours -> legacy `§` code (0-f).
fn legacy_color_code(name: &str) -> Option<char> {
    Some(match name {
        "black" => '0',
        "dark_blue" => '1',
        "dark_green" => '2',
        "dark_aqua" => '3',
        "dark_red" => '4',
        "dark_purple" => '5',
        "gold" => '6',
        "gray" => '7',
        "dark_gray" => '8',
        "blue" => '9',
        "green" => 'a',
        "aqua" => 'b',
        "red" => 'c',
        "light_purple" => 'd',
        "yellow" => 'e',
        "white" => 'f',
        _ => return None,
    })
}

/// Effective formatting state while walking a chat component tree.
/// Children inherit the parent style; their own fields override it.
#[derive(Default, Clone, PartialEq)]
struct ChatStyle {
    /// `§` payload: a single legacy code char, or `#rrggbb` for hex colours.
    color: Option<String>,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
    obfuscated: bool,
}

impl ChatStyle {
    fn from_map(map: &serde_json::Map<String, serde_json::Value>, parent: &ChatStyle) -> Self {
        let mut s = parent.clone();
        if let Some(c) = map.get("color").and_then(|x| x.as_str()) {
            s.color = Some(c.to_string());
        }
        // `false` explicitly overrides an inherited `true`.
        if let Some(b) = map.get("bold").and_then(|x| x.as_bool()) {
            s.bold = b;
        }
        if let Some(b) = map.get("italic").and_then(|x| x.as_bool()) {
            s.italic = b;
        }
        if let Some(b) = map.get("underlined").and_then(|x| x.as_bool()) {
            s.underlined = b;
        }
        if let Some(b) = map.get("strikethrough").and_then(|x| x.as_bool()) {
            s.strikethrough = b;
        }
        if let Some(b) = map.get("obfuscated").and_then(|x| x.as_bool()) {
            s.obfuscated = b;
        }
        s
    }

    /// Emit this style as legacy `§` codes (reset first, colour, then formats).
    fn write_codes(&self, out: &mut String) {
        out.push('§');
        out.push('r');
        if let Some(color) = &self.color {
            if color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                // Custom hex extension understood by the UI: `§#rrggbb`.
                out.push('§');
                out.push_str(&color.to_ascii_lowercase());
            } else if let Some(code) = legacy_color_code(color) {
                out.push('§');
                out.push(code);
            }
        }
        if self.bold {
            out.push_str("§l");
        }
        if self.italic {
            out.push_str("§o");
        }
        if self.underlined {
            out.push_str("§n");
        }
        if self.strikethrough {
            out.push_str("§m");
        }
        if self.obfuscated {
            out.push_str("§k");
        }
    }
}

/// Push `text`, emitting `§` style codes whenever the effective style differs
/// from the last one emitted, so the UI can render the same colours and
/// formatting the vanilla client shows.
fn push_styled_text(text: &str, style: &ChatStyle, last: &mut Option<ChatStyle>, out: &mut String) {
    if text.is_empty() || out.len() >= MAX_MOTD_RAW_BYTES {
        return;
    }
    if last.as_ref() != Some(style) {
        // Never open with a bare `§r`: "no style yet" -> default style needs no
        // codes, but any later change (e.g. red -> default) must reset.
        let is_default = *style == ChatStyle::default();
        if !(is_default && last.is_none()) {
            style.write_codes(out);
        }
        *last = Some(style.clone());
    }
    let rem = MAX_MOTD_RAW_BYTES.saturating_sub(out.len());
    if text.len() <= rem {
        out.push_str(text);
    } else {
        let mut end = rem;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        out.push_str(&text[..end]);
    }
}

/// Flatten a chat component (string or object tree) into a legacy-coded string
/// that keeps the colours and formatting the vanilla client renders.
fn flatten_chat(v: &serde_json::Value, out: &mut String) {
    flatten_styled(v, &ChatStyle::default(), &mut None, out);
}

fn flatten_styled(
    v: &serde_json::Value,
    parent: &ChatStyle,
    last: &mut Option<ChatStyle>,
    out: &mut String,
) {
    match v {
        serde_json::Value::String(s) => push_styled_text(s, parent, last, out),
        serde_json::Value::Array(items) => {
            for it in items {
                flatten_styled(it, parent, last, out);
            }
        }
        serde_json::Value::Object(map) => {
            let style = ChatStyle::from_map(map, parent);
            if let Some(t) = map.get("text").and_then(|x| x.as_str()) {
                push_styled_text(t, &style, last, out);
            }
            if let Some(tr) = map.get("translate").and_then(|x| x.as_str()) {
                push_styled_text(tr, &style, last, out);
            }
            if let Some(extra) = map.get("extra") {
                flatten_styled(extra, &style, last, out);
            }
        }
        _ => {}
    }
}

/// Strip legacy `§x` formatting codes (including the `§#rrggbb` hex extension)
/// and collapse whitespace, but keep newlines so the two-line MOTD layout
/// survives.
fn clean_motd(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' {
            match chars.next() {
                Some('#') => {
                    // skip the 6 hex digits
                    for _ in 0..6 {
                        chars.next();
                    }
                }
                Some(_) => {} // drop the colour code char
                None => {}
            }
            continue;
        }
        out.push(c);
    }
    out.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

// ping

/// Resolve `host[:port]` (including IPv6 `[host]:port` / `[host]`) into (host, port).
pub fn split_address(address: &str, fallback_port: u16) -> (String, u16) {
    let addr = address.trim();
    if let Some(rest) = addr.strip_prefix('[') {
        if let Some((ipv6, tail)) = rest.split_once(']') {
            if let Some(port_str) = tail.strip_prefix(':') {
                if let Ok(p) = port_str.parse::<u16>() {
                    return (ipv6.to_string(), p);
                }
            }
            if tail.is_empty() {
                return (ipv6.to_string(), fallback_port);
            }
        }
    }
    if addr.matches(':').count() == 1 {
        if let Some((host, port)) = addr.rsplit_once(':') {
            if let Ok(p) = port.parse::<u16>() {
                return (host.to_string(), p);
            }
        }
    }
    (addr.to_string(), fallback_port)
}

// srv

/// Skip a (possibly compressed) domain name, returning the offset after it.
#[cfg(any(not(windows), test))]
fn skip_dn_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(pos + 2); // compression pointer
        }
        pos += 1 + len as usize;
    }
}

/// Read a (possibly compressed) domain name, returning (name, offset after it).
#[cfg(any(not(windows), test))]
fn read_dn_name(buf: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut jumped = false;
    let mut end = pos;
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 64 {
            return None; // pointer loop
        }
        let len = *buf.get(pos)?;
        if len == 0 {
            if !jumped {
                end = pos + 1;
            }
            break;
        }
        if len & 0xC0 == 0xC0 {
            let ptr = (((len & 0x3F) as usize) << 8) | (*buf.get(pos + 1)? as usize);
            if !jumped {
                end = pos + 2;
                jumped = true;
            }
            pos = ptr;
            continue;
        }
        pos += 1;
        let label = buf.get(pos..pos + len as usize)?;
        labels.push(String::from_utf8_lossy(label).to_string());
        pos += len as usize;
    }
    Some((labels.join("."), end))
}

/// Parse a DNS SRV response, returning (target, port) of the first SRV record.
/// Pure function over the raw UDP payload so it can be unit-tested.
#[cfg(any(not(windows), test))]
fn parse_srv_response(buf: &[u8]) -> Option<(String, u16)> {
    if buf.len() < 12 {
        return None;
    }
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_dn_name(buf, pos)?;
        pos += 4; // qtype + qclass
    }
    for _ in 0..an {
        pos = skip_dn_name(buf, pos)?;
        if pos + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let rdlen = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos.checked_add(rdlen).is_none_or(|end| end > buf.len()) {
            return None;
        }
        if rtype == 33 && rdlen >= 8 {
            let port = u16::from_be_bytes([buf[pos + 4], buf[pos + 5]]);
            let (target, _) = read_dn_name(buf, pos + 6)?;
            let target = target.trim_end_matches('.').to_string();
            if !target.is_empty() {
                return Some((target, port));
            }
        }
        pos += rdlen;
    }
    None
}

/// Build a recursive SRV query for `_minecraft._tcp.<host>`.
#[cfg(any(not(windows), test))]
fn build_srv_query(host: &str, id: u16) -> Option<Vec<u8>> {
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    let mut b = Vec::new();
    b.extend_from_slice(&id.to_be_bytes());
    b.extend_from_slice(&[0x01, 0x00]); // flags: recursion desired
    b.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // qdcount=1
    for label in host.split('.') {
        if label.is_empty() {
            continue;
        }
        if label.len() > 63 {
            return None;
        }
        b.push(label.len() as u8);
        b.extend_from_slice(label.as_bytes());
    }
    b.push(0);
    b.extend_from_slice(&33u16.to_be_bytes()); // qtype: SRV
    b.extend_from_slice(&1u16.to_be_bytes()); // qclass: IN
    Some(b)
}

/// First nameserver from /etc/resolv.conf on Unix. Returns None when unavailable
/// (e.g. Windows) so we never query an unprivileged loopback port.
#[cfg(any(not(windows), test))]
fn nameserver() -> Option<std::net::SocketAddr> {
    #[cfg(unix)]
    {
        let ip = std::fs::read_to_string("/etc/resolv.conf")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.trim_start().starts_with("nameserver"))
                    .and_then(|l| {
                        l.split_whitespace()
                            .nth(1)
                            .and_then(|x| x.parse::<std::net::IpAddr>().ok())
                    })
            })?;
        Some(std::net::SocketAddr::new(ip, 53))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(windows)]
fn resolve_srv_windows(host: &str) -> Option<(String, u16)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    const DNS_TYPE_SRV: u16 = 0x0021;
    const DNS_QUERY_STANDARD: u32 = 0;
    const DNS_FREE_RECORD_LIST: i32 = 1;

    #[repr(C)]
    struct DnsSrvRecordW {
        p_next: *mut DnsSrvRecordW,
        p_name: *mut u16,
        w_type: u16,
        w_data_length: u16,
        flags: u32,
        dw_ttl: u32,
        dw_reserved: u32,
        p_name_target: *const u16,
        w_priority: u16,
        w_weight: u16,
        w_port: u16,
        pad: u16,
    }

    #[link(name = "dnsapi")]
    extern "system" {
        fn DnsQuery_W(
            pszName: *const u16,
            wType: u16,
            Options: u32,
            pExtra: *mut core::ffi::c_void,
            ppQueryResults: *mut *mut DnsSrvRecordW,
            pReserved: *mut core::ffi::c_void,
        ) -> i32;
        fn DnsRecordListFree(pRecordList: *mut DnsSrvRecordW, FreeType: i32);
    }

    let qname = format!("_minecraft._tcp.{host}");
    let wide: Vec<u16> = OsStr::new(&qname)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut head: *mut DnsSrvRecordW = ptr::null_mut();
    let rc = unsafe {
        DnsQuery_W(
            wide.as_ptr(),
            DNS_TYPE_SRV,
            DNS_QUERY_STANDARD,
            ptr::null_mut(),
            &mut head,
            ptr::null_mut(),
        )
    };
    if rc != 0 || head.is_null() {
        return None;
    }
    let mut result: Option<(String, u16)> = None;
    let mut cur = head;
    let mut steps = 0usize;
    while !cur.is_null() && steps < 32 {
        steps += 1;
        let rec = unsafe { &*cur };
        if rec.w_type == DNS_TYPE_SRV && !rec.p_name_target.is_null() && rec.w_port != 0 {
            let mut len = 0usize;
            while len < 512 && unsafe { *rec.p_name_target.add(len) } != 0 {
                len += 1;
            }
            let slice = unsafe { std::slice::from_raw_parts(rec.p_name_target, len) };
            let target = String::from_utf16_lossy(slice)
                .trim_end_matches('.')
                .to_string();
            if validate_server_host(&target).is_ok() {
                result = Some((target, rec.w_port));
                break;
            }
        }
        cur = rec.p_next;
    }
    unsafe { DnsRecordListFree(head, DNS_FREE_RECORD_LIST) };
    result
}

/// Query `_minecraft._tcp.<host>` over UDP (Unix) or Win32 DnsQuery_W (Windows),
/// returning the SRV (target, port).
fn resolve_srv(host: &str) -> Option<(String, u16)> {
    #[cfg(windows)]
    {
        return resolve_srv_windows(host);
    }
    #[cfg(not(windows))]
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let mix = (nanos as u64)
            ^ ((nanos >> 32) as u64)
            ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ store::next_seq().wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let id = ((mix ^ (mix >> 16)) as u16) | 1;
        let query = build_srv_query(&format!("_minecraft._tcp.{host}"), id)?;
        let ns = nameserver()?;
        let bind: &str = if ns.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let sock = UdpSocket::bind(bind).ok()?;
        sock.connect(ns).ok()?;
        sock.send(&query).ok()?;
        sock.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut buf = [0u8; 4096];
        let n = sock.recv(&mut buf).ok()?;
        if buf[..n].len() < 12 || u16::from_be_bytes([buf[0], buf[1]]) != id {
            return None; // not an answer to our query
        }
        let (target, port) = parse_srv_response(&buf[..n])?;
        if port == 0 || validate_server_host(&target).is_err() {
            return None;
        }
        Some((target, port))
    }
}

/// Host:port to actually connect to. SRV records are only consulted for the
/// default port on a hostname (never for IPs), matching the vanilla client.
pub fn resolve_target(address: &str, port: u16) -> (String, u16) {
    if port != 25565 {
        return (address.to_string(), port);
    }
    if address.parse::<std::net::IpAddr>().is_ok() {
        return (address.to_string(), port);
    }
    resolve_srv(address).unwrap_or_else(|| (address.to_string(), port))
}

const MAX_FAVICON_LEN: usize = 256 * 1024;

pub fn sanitize_favicon(raw: &str) -> String {
    const PREFIX: &str = "data:image/png;base64,";
    let trimmed = raw.trim();
    if trimmed.len() > MAX_FAVICON_LEN {
        return String::new();
    }
    let Some(b64) = trimmed.strip_prefix(PREFIX) else {
        return String::new();
    };
    if b64.is_empty()
        || !b64
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\r' | b'\n'))
    {
        return String::new();
    }
    format!("{PREFIX}{}", b64.replace(['\r', '\n'], ""))
}

pub fn validate_server_host(host: &str) -> Result<(), String> {
    if host.is_empty() || host.len() > 255 {
        return Err("Invalid address".into());
    }
    if host.starts_with('-')
        || host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '\\'))
    {
        return Err("Invalid server address".into());
    }
    Ok(())
}

/// Perform a full SLP status ping against one server.
pub fn ping(host: &str, port: u16) -> PingResult {
    let mut res = PingResult::default();

    // SRV lookup (default port on a hostname only) decides the real target.
    let (host, port) = resolve_target(host, port);

    let sock_addr = match (host.as_str(), port).to_socket_addrs() {
        Ok(mut it) => match it.next() {
            Some(a) => a,
            None => {
                res.error = "Could not resolve the address".into();
                return res;
            }
        },
        Err(e) => {
            res.error = format!("DNS error: {e}");
            return res;
        }
    };

    let started = Instant::now();
    let mut stream = match TcpStream::connect_timeout(&sock_addr, CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(e) => {
            res.error = format!("Could not connect: {e}");
            return res;
        }
    };
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    // --- handshake
    let mut hs = Vec::new();
    write_varint(&mut hs, 0x00); // packet id
    write_varint(&mut hs, PROTOCOL_VERSION);
    write_string(&mut hs, &host);
    hs.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut hs, 1); // next state = status
    if stream.write_all(&frame(hs)).is_err() {
        res.error = "Failed to send handshake".into();
        return res;
    }

    // --- status request
    let mut req = Vec::new();
    write_varint(&mut req, 0x00);
    if stream.write_all(&frame(req)).is_err() {
        res.error = "Failed to send status request".into();
        return res;
    }

    // --- status response
    let pkt_len = match read_varint(&mut stream) {
        Ok(v) if (1..=524_288).contains(&v) => v as u64,
        Ok(v) => {
            res.error = format!("Invalid status packet size: {v}");
            return res;
        }
        Err(e) => {
            res.error = format!("Could not read response: {e}");
            return res;
        }
    };
    let mut pkt_reader = (&mut stream).take(pkt_len);
    let packet_id = match read_varint(&mut pkt_reader) {
        Ok(v) => v,
        Err(e) => {
            res.error = format!("Corrupt packet: {e}");
            return res;
        }
    };
    if packet_id != 0x00 {
        res.error = format!("Unexpected packet id: {packet_id}");
        return res;
    }
    let json_str = match read_string(&mut pkt_reader) {
        Ok(s) => s,
        Err(e) => {
            res.error = format!("Invalid JSON: {e}");
            return res;
        }
    };

    // Time to first byte of the status response. Only a fallback: it includes
    // DNS + TCP + the (often huge) status JSON payload, so it is NOT the
    // latency Minecraft shows.
    let status_elapsed = started.elapsed().as_millis() as u64;
    res.online = true;

    let parsed: serde_json::Value = match serde_json::from_str(&json_str) {
        Ok(v) => v,
        Err(_) => {
            res.motd = clean_motd(&json_str);
            res.latency_ms = status_elapsed;
            return res;
        }
    };

    if let Some(ver) = parsed.get("version") {
        if let Some(name) = ver.get("name").and_then(|x| x.as_str()) {
            res.version = name.chars().take(MAX_VERSION_CHARS).collect();
        }
    }
    if let Some(players) = parsed.get("players") {
        res.players_online = players.get("online").and_then(|x| x.as_i64()).unwrap_or(0);
        res.players_max = players.get("max").and_then(|x| x.as_i64()).unwrap_or(0);
    }
    if let Some(desc) = parsed.get("description") {
        let mut raw = String::new();
        flatten_chat(desc, &mut raw);
        // Keep the colour codes for the UI, and a plain version for tooltips.
        res.motd_raw = raw.trim().to_string();
        res.motd = clean_motd(&raw);
    }
    if let Some(fav) = parsed.get("favicon").and_then(|x| x.as_str()) {
        res.favicon = sanitize_favicon(fav);
    }

    // --- ping/pong round-trip: this is what Minecraft displays as latency.
    // Send a ping packet carrying a timestamp, then wait for the pong echo.
    let mut ping_pkt = Vec::new();
    write_varint(&mut ping_pkt, 0x01);
    let payload: i64 = 0x5A17_0000_0000_0000u64 as i64;
    ping_pkt.extend_from_slice(&payload.to_be_bytes());

    let rtt_start = Instant::now();
    let mut measured: Option<u64> = None;
    if stream.write_all(&frame(ping_pkt)).is_ok() {
        // pong frame: VarInt length, VarInt packet id (0x01), i64 payload
        if read_varint(&mut stream).is_ok() && read_varint(&mut stream).ok() == Some(0x01) {
            let mut echo = [0u8; 8];
            if stream.read_exact(&mut echo).is_ok() {
                measured = Some(rtt_start.elapsed().as_millis() as u64);
            }
        }
    }

    // Prefer the true round-trip; fall back to status time if the server
    // closed the socket before answering the ping.
    res.latency_ms = measured.unwrap_or(status_elapsed);

    res
}

// commands

#[tauri::command]
pub fn list_servers() -> Vec<ServerEntry> {
    load_servers()
}

#[tauri::command]
pub fn add_server(name: String, address: String, port: Option<u16>) -> Result<ServerEntry, String> {
    let address = address.trim().to_string();
    if address.is_empty() {
        return Err("Address cannot be empty".into());
    }
    let (host, resolved_port) = split_address(&address, port.unwrap_or(25565));
    validate_server_host(&host)?;
    let _g = SERVERS_LOCK.lock().ok();
    let mut list = load_servers_unlocked();
    if list
        .iter()
        .any(|s| s.address.eq_ignore_ascii_case(&host) && s.port == resolved_port)
    {
        return Err("This server is already in your list".into());
    }
    let name = if name.trim().is_empty() {
        host.clone()
    } else {
        name.trim().to_string()
    };
    let entry = ServerEntry {
        id: format!(
            "srv-{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            store::next_seq()
        ),
        name,
        address: host,
        port: resolved_port,
        favorite: false,
        added_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        last_played_at: 0,
    };
    list.push(entry.clone());
    save_servers_unlocked(&list);
    Ok(entry)
}

#[tauri::command]
pub fn delete_server(id: String) -> Result<(), String> {
    let _g = SERVERS_LOCK.lock().ok();
    let mut list = load_servers_unlocked();
    list.retain(|s| s.id != id);
    save_servers_unlocked(&list);
    Ok(())
}

#[tauri::command]
pub fn toggle_server_favorite(id: String) -> Result<bool, String> {
    let _g = SERVERS_LOCK.lock().ok();
    let mut list = load_servers_unlocked();
    let mut now = false;
    for s in list.iter_mut() {
        if s.id == id {
            s.favorite = !s.favorite;
            now = s.favorite;
        }
    }
    save_servers_unlocked(&list);
    Ok(now)
}

#[tauri::command]
pub async fn ping_server(id: String) -> Result<PingResult, String> {
    let list = load_servers();
    let entry = list
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Không tìm thấy server".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        ping(&entry.address, entry.port)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ping_all_servers() -> Result<Vec<(String, PingResult)>, String> {
    use std::sync::Arc;
    let list = load_servers();
    let sem = Arc::new(tokio::sync::Semaphore::new(16));
    let handles: Vec<_> = list
        .into_iter()
        .map(|s| {
            let sem = sem.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                tauri::async_runtime::spawn_blocking(move || {
                    let r = ping(&s.address, s.port);
                    (s.id, r)
                })
                .await
            })
        })
        .collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(Ok(v)) = h.await {
            out.push(v);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flatten_chat_keeps_legacy_codes() {
        let mut out = String::new();
        flatten_chat(&json!("§aHypixel Network §c[1.8/26.3]"), &mut out);
        assert_eq!(out, "§aHypixel Network §c[1.8/26.3]");
    }

    #[test]
    fn flatten_chat_emits_named_color_codes() {
        let mut out = String::new();
        flatten_chat(
            &json!({"text":"","extra":[{"color":"white","text":"A"},{"text":"B"}]}),
            &mut out,
        );
        assert!(out.contains("§f"), "named colour should become §f: {out}");
        assert!(out.contains('A') && out.contains('B'), "text must survive: {out}");
    }

    #[test]
    fn flatten_chat_emits_hex_colour_and_bold() {
        let mut out = String::new();
        flatten_chat(
            &json!({
                "text": "",
                "extra": [
                    {"color":"#3AA9FF","extra":[{"bold":true,"text":"CᴜʙᴇCʀᴀꜰᴛ Gᴀᴍᴇꜱ"}],"text":""}
                ]
            }),
            &mut out,
        );
        assert!(out.contains("§#3aa9ff"), "hex colour should become §#3aa9ff: {out}");
        assert!(out.contains("§l"), "bold should become §l: {out}");
        assert!(out.contains("CᴜʙᴇCʀᴀꜰᴛ Gᴀᴍᴇꜱ"), "text must survive: {out}");
    }

    #[test]
    fn flatten_chat_child_inherits_parent_colour() {
        let mut out = String::new();
        flatten_chat(
            &json!({"color":"gold","extra":[{"text":"A"},{"text":"B"}],"text":""}),
            &mut out,
        );
        assert!(out.contains("§6"), "children should inherit gold: {out}");
    }

    #[test]
    fn flatten_chat_resets_formatting_between_styles() {
        let mut out = String::new();
        flatten_chat(
            &json!({"text":"","extra":[{"bold":true,"text":"B"},{"text":"plain"}]}),
            &mut out,
        );
        let plain_idx = out.find("plain").expect("plain text present");
        let before = &out[..plain_idx];
        assert!(before.contains("§r"), "style change must reset formatting: {out}");
        assert!(
            !before[before.rfind("§r").unwrap()..].contains("§l"),
            "plain segment must not be bold: {out}"
        );
    }

    #[test]
    fn clean_motd_strips_legacy_and_hex_codes() {
        assert_eq!(clean_motd("§aHi §#ff0000there"), "Hi there");
        assert_eq!(clean_motd("§lBold"), "Bold");
    }

    #[test]
    fn parse_srv_response_reads_target_and_port() {
        // header: id, RD=1, qdcount=1, ancount=1
        let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        // question: _minecraft._tcp.example.com SRV IN
        for l in ["_minecraft", "_tcp", "example", "com"] {
            b.push(l.len() as u8);
            b.extend_from_slice(l.as_bytes());
        }
        b.push(0);
        b.extend_from_slice(&33u16.to_be_bytes());
        b.extend_from_slice(&1u16.to_be_bytes());
        // answer: name = compression pointer to offset 12
        b.extend_from_slice(&[0xC0, 0x0C]);
        b.extend_from_slice(&33u16.to_be_bytes()); // type SRV
        b.extend_from_slice(&1u16.to_be_bytes()); // class IN
        b.extend_from_slice(&300u32.to_be_bytes()); // ttl
        // rdata: priority=5, weight=10, port=25565, target=mc.example.net
        let mut rd = vec![0, 5, 0, 10];
        rd.extend_from_slice(&25565u16.to_be_bytes());
        for l in ["mc", "example", "net"] {
            rd.push(l.len() as u8);
            rd.extend_from_slice(l.as_bytes());
        }
        rd.push(0);
        b.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        b.extend_from_slice(&rd);
        assert_eq!(
            parse_srv_response(&b),
            Some(("mc.example.net".into(), 25565))
        );
    }

    #[test]
    fn parse_srv_response_without_answers_is_none() {
        let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in ["_minecraft", "_tcp", "example", "com"] {
            b.push(l.len() as u8);
            b.extend_from_slice(l.as_bytes());
        }
        b.push(0);
        b.extend_from_slice(&33u16.to_be_bytes());
        b.extend_from_slice(&1u16.to_be_bytes());
        assert_eq!(parse_srv_response(&b), None);
    }

    #[test]
    fn resolve_target_skips_ips_and_explicit_ports() {
        assert_eq!(resolve_target("1.2.3.4", 25565), ("1.2.3.4".into(), 25565));
        assert_eq!(
            resolve_target("mc.example.com", 25566),
            ("mc.example.com".into(), 25566)
        );
    }

    #[test]
    fn servers_dat_roundtrip_preserves_icon_and_accept_textures() {
        let original = vec![NbtServerRow {
            name: "Hypixel".into(),
            ip: "mc.hypixel.net".into(),
            icon: Some("iVBORw0KGgo=".into()),
            accept_textures: Some(1),
            hidden: Some(0),
        }];
        let bytes = serialize_servers_dat(&original);
        let parsed = parse_servers_dat(&bytes).expect("roundtrip parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Hypixel");
        assert_eq!(parsed[0].ip, "mc.hypixel.net");
        assert_eq!(parsed[0].icon.as_deref(), Some("iVBORw0KGgo="));
        assert_eq!(parsed[0].accept_textures, Some(1));
        assert_eq!(parsed[0].hidden, Some(0));
    }

    #[test]
    fn parse_srv_response_handles_truncated_rdata_without_panic() {
        // Header: id, flags, qdcount=0, ancount=1
        let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 0, 0, 1, 0, 0, 0, 0];
        // Root name (0x00), rtype=33 (SRV), class=1, ttl=0, rdlen=20 - but only 2 bytes follow!
        b.push(0);
        b.extend_from_slice(&33u16.to_be_bytes());
        b.extend_from_slice(&1u16.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(&20u16.to_be_bytes());
        b.extend_from_slice(&[0, 1]);
        assert_eq!(parse_srv_response(&b), None);
    }

    #[test]
    fn sanitize_favicon_allows_only_png_data_uri() {
        assert_eq!(
            sanitize_favicon("data:image/png;base64,iVBORw0KGgo="),
            "data:image/png;base64,iVBORw0KGgo="
        );
        assert_eq!(sanitize_favicon("data:image/svg+xml;base64,PHN2Zz4="), "");
        assert_eq!(sanitize_favicon("https://cdn.modrinth.com/evil.png"), "");
        assert_eq!(sanitize_favicon("javascript:alert(1)"), "");
    }

    #[test]
    fn validate_server_host_rejects_flags_and_spaces() {
        assert!(validate_server_host("mc.hypixel.net").is_ok());
        assert!(validate_server_host("2001:db8::1").is_ok());
        assert!(validate_server_host("--jvmFlag").is_err());
        assert!(validate_server_host("bad host").is_err());
        assert!(validate_server_host("").is_err());
    }

    #[test]
    fn split_address_supports_ipv6_and_ports() {
        assert_eq!(
            split_address("[2001:db8::1]:25566", 25565),
            ("2001:db8::1".into(), 25566)
        );
        assert_eq!(
            split_address("[2001:db8::1]", 25565),
            ("2001:db8::1".into(), 25565)
        );
        assert_eq!(
            split_address("2001:db8::1", 25565),
            ("2001:db8::1".into(), 25565)
        );
        assert_eq!(
            split_address("play.example.com:25570", 25565),
            ("play.example.com".into(), 25570)
        );
    }

    #[test]
    fn nbt_rejects_oversized_list_and_skips_oversized_icon_without_corruption() {
        // Malcrafted TAG_List header claiming i32::MAX entries must fail closed cleanly.
        let mut bad = vec![0x0A, 0x00, 0x00, 0x09, 0x00, 0x07];
        bad.extend_from_slice(b"servers");
        bad.push(0x0A); // elem type TAG_Compound
        bad.extend_from_slice(&i32::MAX.to_be_bytes());
        assert!(parse_servers_dat(&bad).is_err());

        // Oversized icon (> u16::MAX) must be omitted rather than u16-truncated into corrupt NBT.
        let huge_icon = "A".repeat(70_000);
        let rows = vec![NbtServerRow {
            name: "BigIcon".into(),
            ip: "mc.example.com".into(),
            icon: Some(huge_icon),
            accept_textures: Some(1),
            hidden: Some(0),
        }];
        let bytes = serialize_servers_dat(&rows);
        let parsed = parse_servers_dat(&bytes).expect("valid NBT even with oversized icon");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "BigIcon");
        assert_eq!(parsed[0].icon, None);

        // Modified UTF-8 NUL (0xC0 0x80) decodes cleanly.
        assert_eq!(decode_mutf8(&[b'A', 0xC0, 0x80, b'B']), "A\0B");
    }

    #[test]
    fn chat_style_unknown_color_and_non_hex_do_not_emit_dangling_section_sign() {
        let unknown = ChatStyle {
            color: Some("reset".into()),
            ..Default::default()
        };
        let mut out = String::new();
        unknown.write_codes(&mut out);
        assert_eq!(out, "§r", "unknown color must not leave a trailing bare §");

        let non_hex = ChatStyle {
            color: Some("#zzzzzz".into()),
            ..Default::default()
        };
        let mut out2 = String::new();
        non_hex.write_codes(&mut out2);
        assert_eq!(out2, "§r", "non-hex 7-byte color must not be emitted");

        let valid_hex = ChatStyle {
            color: Some("#1a2B3c".into()),
            ..Default::default()
        };
        let mut out3 = String::new();
        valid_hex.write_codes(&mut out3);
        assert_eq!(out3, "§r§#1a2b3c");
    }
}

#[tauri::command]
pub async fn ping_address(address: String, port: Option<u16>) -> Result<PingResult, String> {
    let (host, p) = split_address(&address, port.unwrap_or(25565));
    validate_server_host(&host)?;
    tauri::async_runtime::spawn_blocking(move || ping(&host, p))
        .await
        .map_err(|e| e.to_string())
}
