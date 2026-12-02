use crate::auth;
use crate::mojang;
use crate::store::{self, Account};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const EMBEDDED_SKIN_AGENT: &[u8] = include_bytes!("../agents/rime-skin-agent.jar");
const MAX_TEXTURE_BYTES: usize = 2 * 1024 * 1024;
static WARDROBE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct AccountWardrobe {
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub skin_id: Option<String>,
    #[serde(default)]
    pub skin_name: Option<String>,
    #[serde(default)]
    pub skin_cdn: Option<String>,
    #[serde(default)]
    pub cape_id: Option<String>,
    #[serde(default)]
    pub cape_name: Option<String>,
    #[serde(default)]
    pub cape_cdn: Option<String>,
}

fn default_model() -> String {
    "classic".into()
}

#[derive(Serialize, Deserialize, Clone)]
pub struct WardrobeItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub model: String,
    pub added_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct WardrobeStore {
    #[serde(default)]
    pub accounts: BTreeMap<String, AccountWardrobe>,
    #[serde(default)]
    pub custom_skins: Vec<WardrobeItem>,
    #[serde(default)]
    pub custom_capes: Vec<WardrobeItem>,
}

fn wardrobe_root() -> PathBuf {
    store::root().join("wardrobe")
}
fn skins_dir() -> PathBuf {
    wardrobe_root().join("skins")
}
fn capes_dir() -> PathBuf {
    wardrobe_root().join("capes")
}
fn library_skins_dir() -> PathBuf {
    wardrobe_root().join("library").join("skins")
}
fn library_capes_dir() -> PathBuf {
    wardrobe_root().join("library").join("capes")
}
fn wardrobe_json_path() -> PathBuf {
    wardrobe_root().join("wardrobe.json")
}

fn load_wardrobe_store() -> WardrobeStore {
    let _g = WARDROBE_LOCK.lock().ok();
    store::read_json(&wardrobe_json_path()).unwrap_or_default()
}

fn update_wardrobe_store<R>(f: impl FnOnce(&mut WardrobeStore) -> R) -> Result<R, String> {
    let _g = WARDROBE_LOCK.lock().ok();
    let path = wardrobe_json_path();
    let mut st: WardrobeStore = store::read_json(&path).unwrap_or_default();
    let out = f(&mut st);
    store::write_json(&path, &st)?;
    Ok(out)
}

fn find_case_insensitive_png(dir: &Path, clean_name: &str) -> Option<PathBuf> {
    let want = format!("{clean_name}.png").to_ascii_lowercase();
    let rd = std::fs::read_dir(dir).ok()?;
    rd.flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase() == want)
                .unwrap_or(false)
        })
}

fn remove_case_insensitive_png(dir: &Path, clean_name: &str) -> bool {
    let want = format!("{clean_name}.png").to_ascii_lowercase();
    let mut removed = false;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().to_ascii_lowercase() == want
                && std::fs::remove_file(e.path()).is_ok()
            {
                removed = true;
            }
        }
    }
    removed
}

fn migrate_legacy_csl_skin(clean_name: &str) {
    let target = skins_dir().join(format!("{clean_name}.png"));
    if target.is_file() {
        return;
    }
    for base in [store::active_game_dir(), store::game_dir()] {
        let dir = base.join("CustomSkinLoader").join("LocalSkin").join("skins");
        if let Some(found) = find_case_insensitive_png(&dir, clean_name) {
            if let Ok(bytes) = store::read_file_bounded(&found, MAX_TEXTURE_BYTES) {
                if validate_skin_png(&bytes).is_ok() {
                    let _ = store::write_bytes_atomic(&target, &bytes);
                    break;
                }
            }
        }
    }
}

pub fn get_skin_bytes(name: &str) -> Option<Vec<u8>> {
    let clean = auth::validate_player_name(name).ok()?;
    migrate_legacy_csl_skin(&clean);
    let p = find_case_insensitive_png(&skins_dir(), &clean)?;
    let meta = std::fs::symlink_metadata(&p).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_TEXTURE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    validate_skin_png(&bytes).ok()?;
    Some(bytes)
}

pub fn get_cape_bytes(name: &str) -> Option<Vec<u8>> {
    let clean = auth::validate_player_name(name).ok()?;
    let p = find_case_insensitive_png(&capes_dir(), &clean)?;
    let meta = std::fs::symlink_metadata(&p).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_TEXTURE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    let (_, _, norm) = validate_and_normalize_cape_png(&bytes).ok()?;
    Some(norm)
}

// ---- PNG parsing & validation (zero extra image crates) ----

fn parse_ihdr(bytes: &[u8]) -> Result<(u32, u32, u8, u8), String> {
    if bytes.is_empty() || bytes.len() > MAX_TEXTURE_BYTES {
        return Err("Texture file must be a PNG under 2 MB".into());
    }
    if bytes.len() < 33 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return Err("File is not a valid PNG image".into());
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let bit_depth = bytes[24];
    let color_type = bytes[25];
    let compression = bytes[26];
    let filter = bytes[27];
    let interlace = bytes[28];
    if compression != 0 || filter != 0 {
        return Err("Unsupported PNG compression or filter method".into());
    }
    if interlace != 0 {
        return Err("Interlaced (Adam7) PNGs are not supported - re-save as standard PNG".into());
    }
    Ok((w, h, bit_depth, color_type))
}

fn decode_png_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h, bit_depth, color_type) = parse_ihdr(bytes).ok()?;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let valid_mode = matches!(
        (color_type, bit_depth),
        (6, 8) | (2, 8) | (0, 8) | (4, 8) | (3, 1 | 2 | 4 | 8)
    );
    if !valid_mode {
        return None;
    }
    let mut plte: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();
    let mut pos = 8usize;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            return None;
        }
        if kind == b"PLTE" {
            for c in bytes[data_start..data_end].chunks_exact(3) {
                plte.push([c[0], c[1], c[2]]);
            }
        } else if kind == b"tRNS" {
            trns.extend_from_slice(&bytes[data_start..data_end]);
        } else if kind == b"IDAT" {
            if idat.len().saturating_add(len) > 4 * 1024 * 1024 {
                return None;
            }
            idat.extend_from_slice(&bytes[data_start..data_end]);
        } else if kind == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }
    if color_type == 3 && plte.is_empty() {
        return None;
    }

    let bpp_filter: usize = match color_type {
        6 => 4,
        2 => 3,
        4 => 2,
        _ => 1,
    };
    let stride = if color_type == 3 && bit_depth < 8 {
        ((w as usize) * (bit_depth as usize)).div_ceil(8)
    } else {
        (w as usize).checked_mul(bpp_filter)?
    };
    let expected_raw = (h as usize).checked_mul(1 + stride)?;
    let z = flate2::read::ZlibDecoder::new(&idat[..]);
    let mut raw = Vec::with_capacity(expected_raw);
    if z.take(expected_raw as u64 + 1).read_to_end(&mut raw).is_err() || raw.len() != expected_raw {
        return None;
    }
    let mut recon = vec![0u8; (h as usize) * stride];
    for y in 0..h as usize {
        let f = raw[y * (1 + stride)];
        let src = &raw[y * (1 + stride) + 1..(y + 1) * (1 + stride)];
        let dst_off = y * stride;
        for x in 0..stride {
            let a = if x >= bpp_filter { recon[dst_off + x - bpp_filter] } else { 0 };
            let b = if y > 0 { recon[dst_off - stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp_filter {
                recon[dst_off - stride + x - bpp_filter]
            } else {
                0
            };
            let val = match f {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((a as u16 + b as u16) / 2) as u8),
                4 => {
                    let pa = (b as i32 - c as i32).abs();
                    let pb = (a as i32 - c as i32).abs();
                    let pc = (a as i32 + b as i32 - 2 * c as i32).abs();
                    let pr = if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c };
                    src[x].wrapping_add(pr)
                }
                _ => return None,
            };
            recon[dst_off + x] = val;
        }
    }
    if color_type == 6 {
        return Some((w, h, recon));
    }
    let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
    match color_type {
        2 => {
            for chunk in recon.chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        0 => {
            for &g in &recon {
                let a = if trns.len() >= 2 && g == trns[1] { 0 } else { 255 };
                rgba.extend_from_slice(&[g, g, g, a]);
            }
        }
        4 => {
            for chunk in recon.chunks_exact(2) {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
        }
        3 => {
            let mask = (1u8 << bit_depth) - 1;
            let ppb = 8 / (bit_depth as usize);
            for y in 0..h as usize {
                let row = &recon[y * stride..(y + 1) * stride];
                for x in 0..w as usize {
                    let idx = if bit_depth == 8 {
                        row[x] as usize
                    } else {
                        let byte = row[x / ppb];
                        let shift = 8 - (bit_depth as usize) * (1 + (x % ppb));
                        ((byte >> shift) & mask) as usize
                    };
                    let rgb = plte.get(idx).copied().unwrap_or([0, 0, 0]);
                    let alpha = trns.get(idx).copied().unwrap_or(255);
                    rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
                }
            }
        }
        _ => return None,
    }
    Some((w, h, rgba))
}

fn encode_png_rgba(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write as _;

    let stride = (w as usize) * 4;
    let mut raw = Vec::with_capacity((h as usize) * (1 + stride));
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&raw).map_err(|e| e.to_string())?;
    let idat = enc.finish().map_err(|e| e.to_string())?;

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

    let mut out = Vec::with_capacity(64 + idat.len());
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &idat);
    write_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn png_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(kind);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&png_crc32(&crc_buf).to_be_bytes());
}

pub(crate) fn decode_png_rgba_pub(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    decode_png_rgba(bytes)
}

pub(crate) fn encode_png_rgba_pub(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    encode_png_rgba(w, h, rgba)
}

fn detect_skin_model(bytes: &[u8], w: u32, h: u32) -> String {
    if w != h || w < 64 {
        return "classic".into();
    }
    let Some((dw, dh, rgba)) = decode_png_rgba(bytes) else {
        return "classic".into();
    };
    if dw != w || dh != h {
        return "classic".into();
    }
    let scale = (w / 64).max(1) as usize;
    // Pixel region (54..56, 20..32) on the 64x64 right arm is transparent on slim 3px skins.
    for y in (20 * scale)..(32 * scale) {
        for x in (54 * scale)..(56 * scale) {
            let idx = (y * (w as usize) + x) * 4;
            if idx + 3 < rgba.len() && rgba[idx + 3] > 16 {
                return "classic".into();
            }
        }
    }
    "slim".into()
}

pub fn validate_skin_png(bytes: &[u8]) -> Result<(u32, u32, String), String> {
    let (w, h, _, _) = parse_ihdr(bytes)?;
    let valid_dim = (64..=1024).contains(&w) && (w == h || w == h.saturating_mul(2));
    if !valid_dim {
        return Err(format!(
            "Invalid Minecraft skin size ({w}×{h}) - expected 64×64, 64×32, or HD 1:1 / 2:1 PNG"
        ));
    }
    let model = detect_skin_model(bytes, w, h);
    Ok((w, h, model))
}

pub fn validate_and_normalize_cape_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, _, color_type) = parse_ihdr(bytes)?;
    if (64..=2048).contains(&w) && w == h.saturating_mul(2) {
        if color_type == 3 {
            if let Some((dw, dh, rgba)) = decode_png_rgba(bytes) {
                if let Ok(reencoded) = encode_png_rgba(dw, dh, &rgba) {
                    return Ok((dw, dh, reencoded));
                }
            }
        }
        return Ok((w, h, bytes.to_vec()));
    }
    if (12..=64).contains(&w) && (12..=34).contains(&h) {
        let Some((dw, dh, src)) = decode_png_rgba(bytes) else {
            return Err("Could not decode cropped cape PNG".into());
        };
        let out_w = if dw <= 32 && dh <= 32 { 64u32 } else { 128u32 };
        let out_h = out_w / 2;
        let mut dst = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
        for y in 0..(dh.min(out_h) as usize) {
            let copy_w = dw.min(out_w) as usize;
            let src_row = &src[y * (dw as usize) * 4..y * (dw as usize) * 4 + copy_w * 4];
            let dst_off = y * (out_w as usize) * 4;
            dst[dst_off..dst_off + src_row.len()].copy_from_slice(src_row);
        }
        let encoded = encode_png_rgba(out_w, out_h, &dst)?;
        return Ok((out_w, out_h, encoded));
    }
    Err(format!(
        "Invalid Minecraft cape size ({w}×{h}) - expected 64×32 (2:1) or 22×17 PNG"
    ))
}

// ---- Loopback HTTP Server (zero idle CPU, instant cache-busted local delivery) ----

struct LocalSkinServer {
    port: u16,
    token: String,
    secret: String,
    prop_marker: String,
    textures: Arc<RwLock<HashMap<String, Vec<u8>>>>,
    active_player: Arc<RwLock<Option<(String, String)>>>,
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

static SKIN_SERVER: OnceLock<Result<LocalSkinServer, String>> = OnceLock::new();
static SKIN_SERVER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn random_hex(len: usize) -> String {
    let byte_len = len.div_ceil(2).max(16);
    let mut raw = vec![0u8; byte_len];
    if getrandom::getrandom(&mut raw).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut h = Sha256::new();
        h.update(nanos.to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        h.update(store::next_seq().to_le_bytes());
        let fallback = h.finalize();
        let hex_str = hex::encode(fallback);
        return hex_str[..len.min(hex_str.len())].to_string();
    }
    let hex_str = hex::encode(&raw);
    hex_str[..len.min(hex_str.len())].to_string()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn register_texture_url(
    port: u16,
    token: &str,
    textures: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    bytes: Vec<u8>,
) -> String {
    const MAX_CACHED_TEXTURES: usize = 256;
    const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;
    let hash = sha256_hex(&bytes);
    if let Ok(mut map) = textures.write() {
        let total_bytes: usize = map.values().map(|v| v.len()).sum();
        if map.len() >= MAX_CACHED_TEXTURES || total_bytes.saturating_add(bytes.len()) > MAX_CACHED_BYTES {
            // Keep half the cache at most rather than wiping everything blindly,
            // and re-insert our active texture immediately after.
            let drop_n = (map.len() / 2).max(1);
            let keys: Vec<String> = map
                .keys()
                .filter(|k| k.as_str() != hash.as_str())
                .take(drop_n)
                .cloned()
                .collect();
            for k in keys {
                map.remove(&k);
            }
        }
        map.insert(hash.clone(), bytes);
    }
    format!("http://127.0.0.1:{port}/{token}/texture/{hash}")
}

fn build_entry_json(
    clean_name: &str,
    uuid: &str,
    model: &str,
    skin_url: &str,
    cape_url: &str,
) -> serde_json::Value {
    let mut textures_obj = serde_json::Map::new();
    if !skin_url.is_empty() {
        let mut skin_node = serde_json::Map::new();
        skin_node.insert("url".into(), serde_json::Value::String(skin_url.to_string()));
        if model == "slim" {
            skin_node.insert("metadata".into(), serde_json::json!({ "model": "slim" }));
        }
        textures_obj.insert("SKIN".into(), serde_json::Value::Object(skin_node));
    }
    if !cape_url.is_empty() {
        textures_obj.insert("CAPE".into(), serde_json::json!({ "url": cape_url }));
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1_700_000_000_000);
    let payload = serde_json::json!({
        "timestamp": ts,
        "profileId": uuid.replace('-', ""),
        "profileName": clean_name,
        "textures": serde_json::Value::Object(textures_obj),
    });
    let packed_b64 = base64::engine::general_purpose::STANDARD.encode(payload.to_string().as_bytes());
    serde_json::json!({
        "found": !skin_url.is_empty() || !cape_url.is_empty(),
        "name": clean_name,
        "uuid": uuid,
        "skinUrl": skin_url,
        "model": model,
        "capeUrl": cape_url,
        "packedB64": packed_b64
    })
}

fn resolve_local_account_entry(
    port: u16,
    token: &str,
    textures: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    clean_name: &str,
    uuid: &str,
) -> Option<serde_json::Value> {
    let skin_bytes = get_skin_bytes(clean_name);
    let cape_bytes = get_cape_bytes(clean_name);
    if skin_bytes.is_none() && cape_bytes.is_none() {
        return None;
    }
    let model = load_wardrobe_store()
        .accounts
        .get(&clean_name.to_ascii_lowercase())
        .map(|w| w.model.clone())
        .filter(|m| m == "slim" || m == "classic")
        .unwrap_or_else(|| {
            skin_bytes
                .as_deref()
                .and_then(|b| validate_skin_png(b).ok())
                .map(|(_, _, m)| m)
                .unwrap_or_else(|| "classic".into())
        });
    let skin_url = skin_bytes
        .map(|b| register_texture_url(port, token, textures, b))
        .unwrap_or_default();
    let cape_url = cape_bytes
        .map(|b| register_texture_url(port, token, textures, b))
        .unwrap_or_default();
    Some(build_entry_json(clean_name, uuid, &model, &skin_url, &cape_url))
}

async fn write_json_response(stream: &mut tokio::net::TcpStream, body: &serde_json::Value) {
    let raw = body.to_string();
    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        raw.len()
    );
    let _ = stream.write_all(hdr.as_bytes()).await;
    let _ = stream.write_all(raw.as_bytes()).await;
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    host: String,
    secret_hdr: String,
    body: Vec<u8>,
}

fn is_loopback_host_header(host: &str) -> bool {
    let h = host.trim();
    if h.is_empty() {
        return true;
    }
    let bare = h.split(':').next().unwrap_or("");
    bare.eq_ignore_ascii_case("localhost") || bare == "127.0.0.1"
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<ParsedHttpRequest> {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        const MAX_REQ_BYTES: usize = 48 * 1024;
        let mut buf = Vec::with_capacity(2048);
        let mut tmp = [0u8; 2048];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
            if buf.len() > 8192 {
                return None;
            }
        };
        let head_str = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = head_str.lines();
        let first = lines.next().unwrap_or("");
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut content_len: usize = 0;
        let mut host = String::new();
        let mut secret_hdr = String::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if key.eq_ignore_ascii_case("content-length") {
                    content_len = val.parse().unwrap_or(0);
                } else if key.eq_ignore_ascii_case("host") {
                    host = val.to_string();
                } else if key.eq_ignore_ascii_case("x-snowy-secret") {
                    secret_hdr = val.to_string();
                }
            }
        }
        if content_len > MAX_REQ_BYTES {
            return None;
        }
        let body_start = header_end + 4;
        while buf.len() < body_start + content_len {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.len() > body_start + MAX_REQ_BYTES {
                return None;
            }
        }
        let body_end = (body_start + content_len).min(buf.len());
        Some(ParsedHttpRequest {
            method,
            path,
            host,
            secret_hdr,
            body: buf[body_start..body_end].to_vec(),
        })
    })
    .await
    .ok()
    .flatten()
}

async fn ensure_local_skin_server() -> Result<&'static LocalSkinServer, String> {
    if let Some(res) = SKIN_SERVER.get() {
        return res.as_ref().map_err(|e| e.clone());
    }
    let _g = SKIN_SERVER_LOCK.lock().await;
    if let Some(res) = SKIN_SERVER.get() {
        return res.as_ref().map_err(|e| e.clone());
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed to start local skin server: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let token = random_hex(32);
    let secret = random_hex(32);
    let prop_marker = random_hex(32);
    let textures: Arc<RwLock<HashMap<String, Vec<u8>>>> = Arc::new(RwLock::new(HashMap::new()));
    let active_player: Arc<RwLock<Option<(String, String)>>> = Arc::new(RwLock::new(None));
    let conn_limit = Arc::new(tokio::sync::Semaphore::new(32));

    let tok_clone = token.clone();
    let sec_clone = secret.clone();
    let tex_clone = textures.clone();
    let act_clone = active_player.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                continue;
            };
            let Ok(permit) = conn_limit.clone().try_acquire_owned() else {
                drop(stream);
                continue;
            };
            let tok = tok_clone.clone();
            let sec = sec_clone.clone();
            let tex = tex_clone.clone();
            let act = act_clone.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = permit;
                let Some(req) = read_http_request(&mut stream).await else {
                    return;
                };
                if !is_loopback_host_header(&req.host) {
                    let _ = stream
                        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                }
                let method = req.method.as_str();
                let path = req.path.as_str();
                let tex_prefix = format!("/{tok}/texture/");
                let resolve_prefix = format!("/{tok}/resolve/");
                let session_path = format!("/{tok}/session");
                let telemetry_path = format!("/{tok}/telemetry");

                if method == "GET" && path.starts_with(&tex_prefix) {
                    let hash = path[tex_prefix.len()..].split('?').next().unwrap_or("");
                    let found = tex.read().ok().and_then(|map| map.get(hash).cloned());
                    if let Some(bytes) = found {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: public, max-age=86400\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&bytes).await;
                        return;
                    }
                } else if method == "GET" && path == session_path {
                    if !ct_eq(&req.secret_hdr, &sec) {
                        let _ = stream
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                        return;
                    }
                    let mut entries = Vec::new();
                    let active = act.read().ok().and_then(|g| g.clone());
                    if let Some((name, uuid)) = active {
                        if let Some(entry) = resolve_local_account_entry(port, &tok, &tex, &name, &uuid) {
                            entries.push(entry);
                        }
                    }
                    let resp = serde_json::json!({
                        "skinGen": crate::bridge::current_skin_gen(),
                        "entries": entries
                    });
                    write_json_response(&mut stream, &resp).await;
                    return;
                } else if method == "GET" && path.starts_with(&resolve_prefix) {
                    if !ct_eq(&req.secret_hdr, &sec) {
                        let _ = stream
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                        return;
                    }
                    let raw_name = path[resolve_prefix.len()..].split('?').next().unwrap_or("");
                    if let Ok(clean) = auth::validate_player_name(raw_name) {
                        let uuid = auth::offline_uuid(&clean);
                        if let Some(local_entry) =
                            resolve_local_account_entry(port, &tok, &tex, &clean, &uuid)
                        {
                            write_json_response(&mut stream, &local_entry).await;
                            return;
                        }
                        if let Some(remote) = crate::skin_sync::resolve_remote_player(&clean).await {
                            let skin_url = remote
                                .skin_bytes
                                .map(|b| register_texture_url(port, &tok, &tex, b))
                                .unwrap_or_default();
                            let cape_url = remote
                                .cape_bytes
                                .map(|b| register_texture_url(port, &tok, &tex, b))
                                .unwrap_or_default();
                            let entry =
                                build_entry_json(&clean, &uuid, &remote.model, &skin_url, &cape_url);
                            write_json_response(&mut stream, &entry).await;
                            return;
                        }
                    }
                    write_json_response(&mut stream, &serde_json::json!({ "found": false })).await;
                    return;
                } else if method == "POST" && path == telemetry_path {
                    if !ct_eq(&req.secret_hdr, &sec) {
                        let _ = stream
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                        return;
                    }
                    let Ok(sample) =
                        serde_json::from_slice::<crate::bridge::TelemetrySample>(&req.body)
                    else {
                        let _ = stream
                            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                        return;
                    };
                    let reply = crate::bridge::record_telemetry(sample);
                    let val = serde_json::to_value(reply).unwrap_or_else(|_| serde_json::json!({}));
                    write_json_response(&mut stream, &val).await;
                    return;
                }

                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            });
        }
    });

    let _ = SKIN_SERVER.set(Ok(LocalSkinServer {
        port,
        token,
        secret,
        prop_marker,
        textures,
        active_player,
    }));
    SKIN_SERVER
        .get()
        .expect("skin server initialized")
        .as_ref()
        .map_err(|e| e.clone())
}

// ---- Sync with CustomSkinLoader & Prepare -javaagent for Vanilla/Modded ----

fn ensure_csl_local_config(base: &Path) {
    let cfg_path = base.join("CustomSkinLoader").join("CustomSkinLoader.json");
    if cfg_path.exists() {
        return;
    }
    let default_cfg = serde_json::json!({
        "enable": true,
        "loadlist": [
            {
                "name": "LocalSkin",
                "type": "Legacy",
                "checkPNG": false,
                "skin": "LocalSkin/skins/{USERNAME}.png",
                "model": "auto",
                "cape": "LocalSkin/capes/{USERNAME}.png",
                "elytra": "LocalSkin/capes/{USERNAME}.png"
            },
            {
                "name": "Mojang",
                "type": "MojangAPI"
            }
        ]
    });
    let _ = store::write_json(&cfg_path, &default_cfg);
}

fn sync_csl_files(clean_name: &str, instance_dir: &Path, skin: Option<&[u8]>, cape: Option<&[u8]>) {
    let csl_skins = instance_dir.join("CustomSkinLoader").join("LocalSkin").join("skins");
    let csl_capes = instance_dir.join("CustomSkinLoader").join("LocalSkin").join("capes");
    if skin.is_some() || cape.is_some() {
        ensure_csl_local_config(instance_dir);
    }
    if let Some(bytes) = skin {
        remove_case_insensitive_png(&csl_skins, clean_name);
        let _ = store::write_bytes_atomic(&csl_skins.join(format!("{clean_name}.png")), bytes);
    } else {
        remove_case_insensitive_png(&csl_skins, clean_name);
    }
    if let Some(bytes) = cape {
        remove_case_insensitive_png(&csl_capes, clean_name);
        let _ = store::write_bytes_atomic(&csl_capes.join(format!("{clean_name}.png")), bytes);
    } else {
        remove_case_insensitive_png(&csl_capes, clean_name);
    }
}

fn has_enabled_csl_mod(instance_dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(instance_dir.join("mods")) else {
        return false;
    };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        n.contains("customskinloader") && n.ends_with(".jar")
    })
}

fn ensure_agent_jar() -> Result<PathBuf, String> {
    let path = store::root().join("agents").join("rime-skin-agent.jar");
    let want_hash = sha256_hex(EMBEDDED_SKIN_AGENT);
    let up_to_date = path.is_file()
        && mojang::sha256_of(&path)
            .map(|h| h.eq_ignore_ascii_case(&want_hash))
            .unwrap_or(false);
    if !up_to_date {
        store::write_bytes_atomic(&path, EMBEDDED_SKIN_AGENT)?;
    }
    Ok(path)
}

fn publish_active_to_dht(clean_name: &str) {
    let st = load_wardrobe_store();
    let key = clean_name.to_ascii_lowercase();
    let cfg = st.accounts.get(&key).cloned().unwrap_or_default();
    let skin = get_skin_bytes(clean_name);
    let cape = get_cape_bytes(clean_name);
    let model = if cfg.model == "slim" { "slim" } else { "classic" }.to_string();
    crate::skin_sync::spawn_publish_active(
        clean_name.to_string(),
        model,
        skin,
        cfg.skin_cdn,
        cape,
        cfg.cape_cdn,
    );
}

fn notify_live_skin_change(clean_name: &str) {
    publish_active_to_dht(clean_name);
    let lang = store::Settings::load().language;
    let vi = lang.eq_ignore_ascii_case("vi");
    let title = "RimeLauncher";
    let body = if vi {
        "Đã áp dụng Skin & Áo choàng mới trực tiếp!"
    } else {
        "Updated Skin & Cape live in-game!"
    };
    crate::bridge::bump_skin_gen(Some(title), Some(body));
}

pub async fn prepare_skin_agent(
    account: &Account,
    instance_dir: &Path,
    settings: &store::Settings,
    mc_version: &str,
) -> Result<Option<String>, String> {
    let clean = auth::validate_player_name(&account.name)?;
    let skin_bytes = get_skin_bytes(&clean);
    let cape_bytes = get_cape_bytes(&clean);

    sync_csl_files(&clean, instance_dir, skin_bytes.as_deref(), cape_bytes.as_deref());

    if !settings.bridge_enabled {
        return Ok(None);
    }

    let srv = ensure_local_skin_server().await?;
    let agent_jar = ensure_agent_jar()?;
    if let Ok(mut g) = srv.active_player.write() {
        *g = Some((clean.clone(), account.uuid.clone()));
    }

    let csl_present = has_enabled_csl_mod(instance_dir);
    let skin_hook_enabled = !csl_present;
    let mut entries = Vec::new();
    if skin_hook_enabled {
        if let Some(entry) =
            resolve_local_account_entry(srv.port, &srv.token, &srv.textures, &clean, &account.uuid)
        {
            entries.push(entry);
        }
    }

    publish_active_to_dht(&clean);

    let bridge_base = format!("http://127.0.0.1:{}/{}", srv.port, srv.token);
    let session_json = serde_json::json!({
        "secret": srv.secret,
        "propMarker": srv.prop_marker,
        "bridgeUrl": bridge_base,
        "skinGen": crate::bridge::current_skin_gen(),
        "gcSeq": crate::bridge::current_gc_seq(),
        "skinEnabled": skin_hook_enabled,
        "skinSyncEnabled": skin_hook_enabled && settings.skin_p2p_sync,
        "hotReloadEnabled": skin_hook_enabled && settings.bridge_hot_skin,
        "hdSkinEnabled": skin_hook_enabled && settings.bridge_hd_skins,
        "autoGcEnabled": settings.bridge_auto_gc,
        "telemetryEnabled": settings.bridge_telemetry,
        "inGameUiEnabled": settings.bridge_ingame_ui,
        "intervalMs": settings.bridge_interval_ms.clamp(500, 2000),
        "mcVersion": mc_version,
        "lang": settings.language,
        "entries": entries
    });

    let session_path = store::root().join("cache").join("skin-session.json");
    store::write_json_private(&session_path, &session_json)?;

    Ok(Some(format!(
        "-javaagent:{}={}",
        agent_jar.to_string_lossy(),
        session_path.to_string_lossy()
    )))
}

// ---- Wardrobe State & Commands ----

fn to_png_data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn decode_b64_bytes(b64: &str) -> Result<Vec<u8>, String> {
    let raw = b64
        .split_once("base64,")
        .map(|(_, r)| r)
        .unwrap_or(b64)
        .trim();
    if raw.len() > (MAX_TEXTURE_BYTES / 3 + 2) * 4 {
        return Err("Texture exceeds 2 MB limit".into());
    }
    base64::engine::general_purpose::STANDARD
        .decode(raw)
        .map_err(|e| format!("Invalid base64 texture: {e}"))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn build_wardrobe_state(clean_name: &str) -> serde_json::Value {
    let skin_bytes = get_skin_bytes(clean_name);
    let cape_bytes = get_cape_bytes(clean_name);
    let st = load_wardrobe_store();
    let key = clean_name.to_ascii_lowercase();
    let acc_cfg = st.accounts.get(&key).cloned().unwrap_or_default();

    let detected_model = skin_bytes
        .as_deref()
        .and_then(|b| validate_skin_png(b).ok())
        .map(|(_, _, m)| m)
        .unwrap_or_else(|| "classic".into());
    let model = if acc_cfg.model == "slim" || acc_cfg.model == "classic" {
        acc_cfg.model
    } else {
        detected_model
    };

    let custom_skins: Vec<serde_json::Value> = st
        .custom_skins
        .iter()
        .filter_map(|item| {
            mojang::validate_single_segment(&item.id).ok()?;
            let p = library_skins_dir().join(format!("{}.png", item.id));
            let b = store::read_file_bounded(&p, MAX_TEXTURE_BYTES).ok()?;
            Some(serde_json::json!({
                "id": item.id,
                "name": item.name,
                "model": item.model,
                "added_at": item.added_at,
                "data_url": to_png_data_url(&b)
            }))
        })
        .collect();

    let custom_capes: Vec<serde_json::Value> = st
        .custom_capes
        .iter()
        .filter_map(|item| {
            mojang::validate_single_segment(&item.id).ok()?;
            let p = library_capes_dir().join(format!("{}.png", item.id));
            let b = store::read_file_bounded(&p, MAX_TEXTURE_BYTES).ok()?;
            Some(serde_json::json!({
                "id": item.id,
                "name": item.name,
                "added_at": item.added_at,
                "data_url": to_png_data_url(&b)
            }))
        })
        .collect();

    serde_json::json!({
        "name": clean_name,
        "model": model,
        "skin_id": acc_cfg.skin_id,
        "skin_name": acc_cfg.skin_name,
        "cape_id": acc_cfg.cape_id,
        "cape_name": acc_cfg.cape_name,
        "skin_data_url": skin_bytes.as_deref().map(to_png_data_url),
        "cape_data_url": cape_bytes.as_deref().map(to_png_data_url),
        "custom_skins": custom_skins,
        "custom_capes": custom_capes
    })
}

fn apply_skin_bytes(
    clean_name: &str,
    bytes: &[u8],
    label: Option<String>,
    preset_id: Option<String>,
    explicit_model: Option<String>,
    save_to_library: bool,
) -> Result<serde_json::Value, String> {
    let (_, _, auto_model) = validate_skin_png(bytes)?;
    let model = match explicit_model.as_deref() {
        Some("slim") => "slim".to_string(),
        Some("classic") => "classic".to_string(),
        _ => auto_model,
    };

    remove_case_insensitive_png(&skins_dir(), clean_name);
    store::write_bytes_atomic(&skins_dir().join(format!("{clean_name}.png")), bytes)?;

    let clean_label = label.filter(|s| !s.trim().is_empty());
    let mut active_id = preset_id.clone();
    if save_to_library {
        let hash = sha256_hex(bytes);
        let item_id = format!("skin-{}", &hash[..12]);
        let item_name = clean_label
            .clone()
            .unwrap_or_else(|| format!("Skin {}", &hash[..6]));
        store::write_bytes_atomic(&library_skins_dir().join(format!("{item_id}.png")), bytes)?;
        let item_id_clone = item_id.clone();
        let model_clone = model.clone();
        update_wardrobe_store(|st| {
            if !st.custom_skins.iter().any(|x| x.id == item_id_clone) {
                st.custom_skins.insert(
                    0,
                    WardrobeItem {
                        id: item_id_clone.clone(),
                        name: item_name,
                        model: model_clone,
                        added_at: now_secs(),
                    },
                );
            }
        })?;
        active_id = Some(item_id);
    }

    let key = clean_name.to_ascii_lowercase();
    let cdn_url = preset_id
        .as_deref()
        .and_then(|id| id.strip_prefix("online-"))
        .and_then(|h| validate_hex_hash(h).ok())
        .map(|h| format!("https://texture.laby.net/{h}.png"));
    update_wardrobe_store(|st| {
        let entry = st.accounts.entry(key).or_default();
        entry.model = model.clone();
        entry.skin_id = active_id;
        entry.skin_name = clean_label;
        entry.skin_cdn = cdn_url;
    })?;

    let active_dir = store::active_game_dir();
    sync_csl_files(clean_name, &active_dir, Some(bytes), get_cape_bytes(clean_name).as_deref());
    notify_live_skin_change(clean_name);

    Ok(build_wardrobe_state(clean_name))
}

fn apply_cape_bytes(
    clean_name: &str,
    bytes: &[u8],
    label: Option<String>,
    preset_id: Option<String>,
    save_to_library: bool,
) -> Result<serde_json::Value, String> {
    let (_, _, norm_bytes) = validate_and_normalize_cape_png(bytes)?;
    remove_case_insensitive_png(&capes_dir(), clean_name);
    store::write_bytes_atomic(&capes_dir().join(format!("{clean_name}.png")), &norm_bytes)?;

    let clean_label = label.filter(|s| !s.trim().is_empty());
    let mut active_id = preset_id.clone();
    if save_to_library {
        let hash = sha256_hex(&norm_bytes);
        let item_id = format!("cape-{}", &hash[..12]);
        let item_name = clean_label
            .clone()
            .unwrap_or_else(|| format!("Cape {}", &hash[..6]));
        store::write_bytes_atomic(&library_capes_dir().join(format!("{item_id}.png")), &norm_bytes)?;
        let item_id_clone = item_id.clone();
        update_wardrobe_store(|st| {
            if !st.custom_capes.iter().any(|x| x.id == item_id_clone) {
                st.custom_capes.insert(
                    0,
                    WardrobeItem {
                        id: item_id_clone.clone(),
                        name: item_name,
                        model: String::new(),
                        added_at: now_secs(),
                    },
                );
            }
        })?;
        active_id = Some(item_id);
    }

    let key = clean_name.to_ascii_lowercase();
    let cdn_url = preset_id
        .as_deref()
        .and_then(|id| id.strip_prefix("online-"))
        .and_then(|h| validate_hex_hash(h).ok())
        .map(|h| format!("https://texture.laby.net/{h}.png"));
    update_wardrobe_store(|st| {
        let entry = st.accounts.entry(key).or_default();
        entry.cape_id = active_id;
        entry.cape_name = clean_label;
        entry.cape_cdn = cdn_url;
    })?;

    let active_dir = store::active_game_dir();
    sync_csl_files(
        clean_name,
        &active_dir,
        get_skin_bytes(clean_name).as_deref(),
        Some(&norm_bytes),
    );
    notify_live_skin_change(clean_name);

    Ok(build_wardrobe_state(clean_name))
}

#[tauri::command]
pub fn get_wardrobe_state(name: String) -> Result<serde_json::Value, String> {
    let clean = auth::validate_player_name(&name)?;
    Ok(build_wardrobe_state(&clean))
}

#[tauri::command]
pub fn set_skin_data(
    name: String,
    data_b64: String,
    label: Option<String>,
    preset_id: Option<String>,
    model: Option<String>,
    save_to_library: Option<bool>,
) -> Result<serde_json::Value, String> {
    let clean = auth::validate_player_name(&name)?;
    let bytes = decode_b64_bytes(&data_b64)?;
    apply_skin_bytes(
        &clean,
        &bytes,
        label,
        preset_id,
        model,
        save_to_library.unwrap_or(false),
    )
}

#[tauri::command]
pub async fn upload_skin(name: String) -> Result<Option<String>, String> {
    let clean = auth::validate_player_name(&name)?;
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Select Minecraft skin (.png)")
        .add_filter("PNG Skin", &["png"])
        .pick_file()
        .await;
    let Some(handle) = picked else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
        let bytes = store::read_file_bounded(&path, MAX_TEXTURE_BYTES)?;
        apply_skin_bytes(&clean, &bytes, label, None, None, true)?;
        Ok(Some(to_png_data_url(&bytes)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn set_skin_model(name: String, model: String) -> Result<serde_json::Value, String> {
    let clean = auth::validate_player_name(&name)?;
    let norm = if model == "slim" { "slim" } else { "classic" };
    let key = clean.to_ascii_lowercase();
    update_wardrobe_store(|st| {
        st.accounts.entry(key).or_default().model = norm.to_string();
    })?;
    notify_live_skin_change(&clean);
    Ok(build_wardrobe_state(&clean))
}

#[tauri::command]
pub fn remove_skin(name: String) -> Result<bool, String> {
    let clean = auth::validate_player_name(&name)?;
    let mut removed = remove_case_insensitive_png(&skins_dir(), &clean);
    for base in [store::active_game_dir(), store::game_dir()] {
        let dir = base.join("CustomSkinLoader").join("LocalSkin").join("skins");
        if remove_case_insensitive_png(&dir, &clean) {
            removed = true;
        }
    }
    let key = clean.to_ascii_lowercase();
    let _ = update_wardrobe_store(|st| {
        if let Some(a) = st.accounts.get_mut(&key) {
            a.skin_id = None;
            a.skin_name = None;
            a.skin_cdn = None;
        }
    });
    notify_live_skin_change(&clean);
    Ok(removed)
}

#[tauri::command]
pub fn set_cape_data(
    name: String,
    data_b64: String,
    label: Option<String>,
    preset_id: Option<String>,
    save_to_library: Option<bool>,
) -> Result<serde_json::Value, String> {
    let clean = auth::validate_player_name(&name)?;
    let bytes = decode_b64_bytes(&data_b64)?;
    apply_cape_bytes(
        &clean,
        &bytes,
        label,
        preset_id,
        save_to_library.unwrap_or(false),
    )
}

#[tauri::command]
pub async fn upload_cape(name: String) -> Result<Option<serde_json::Value>, String> {
    let clean = auth::validate_player_name(&name)?;
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Select Minecraft cape (.png)")
        .add_filter("PNG Cape", &["png"])
        .pick_file()
        .await;
    let Some(handle) = picked else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
        let bytes = store::read_file_bounded(&path, MAX_TEXTURE_BYTES)?;
        let state = apply_cape_bytes(&clean, &bytes, label, None, true)?;
        Ok(Some(state))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn remove_cape(name: String) -> Result<bool, String> {
    let clean = auth::validate_player_name(&name)?;
    let mut removed = remove_case_insensitive_png(&capes_dir(), &clean);
    for base in [store::active_game_dir(), store::game_dir()] {
        let dir = base.join("CustomSkinLoader").join("LocalSkin").join("capes");
        if remove_case_insensitive_png(&dir, &clean) {
            removed = true;
        }
    }
    let key = clean.to_ascii_lowercase();
    let _ = update_wardrobe_store(|st| {
        if let Some(a) = st.accounts.get_mut(&key) {
            a.cape_id = None;
            a.cape_name = None;
            a.cape_cdn = None;
        }
    });
    notify_live_skin_change(&clean);
    Ok(removed)
}

#[tauri::command]
pub fn delete_wardrobe_item(kind: String, id: String) -> Result<bool, String> {
    mojang::validate_single_segment(&id)?;
    let is_cape = kind == "cape";
    let file = if is_cape {
        library_capes_dir().join(format!("{id}.png"))
    } else {
        library_skins_dir().join(format!("{id}.png"))
    };
    let _ = std::fs::remove_file(&file);
    update_wardrobe_store(|st| {
        let before = if is_cape {
            st.custom_capes.len()
        } else {
            st.custom_skins.len()
        };
        if is_cape {
            st.custom_capes.retain(|x| x.id != id);
            for a in st.accounts.values_mut() {
                if a.cape_id.as_deref() == Some(id.as_str()) {
                    a.cape_id = None;
                }
            }
            st.custom_capes.len() != before
        } else {
            st.custom_skins.retain(|x| x.id != id);
            for a in st.accounts.values_mut() {
                if a.skin_id.as_deref() == Some(id.as_str()) {
                    a.skin_id = None;
                }
            }
            st.custom_skins.len() != before
        }
    })
}

#[tauri::command]
pub async fn import_mojang_skin(
    name: String,
    mojang_username: String,
) -> Result<serde_json::Value, String> {
    let clean_acc = auth::validate_player_name(&name)?;
    let clean_target = auth::validate_player_name(&mojang_username)?;

    let lookup_url = format!("https://api.mojang.com/users/profiles/minecraft/{clean_target}");
    let prof_lookup: serde_json::Value = mojang::fetch_json_retry(
        &lookup_url,
        &format!("Could not find Mojang player '{clean_target}'"),
    )
    .await?;
    let uuid = prof_lookup
        .get("id")
        .and_then(|x| x.as_str())
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| format!("Mojang player '{clean_target}' was not found"))?;
    let canonical_name = prof_lookup
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or(&clean_target)
        .to_string();

    let sess_url = format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}");
    let sess: serde_json::Value = mojang::fetch_json_retry(
        &sess_url,
        "Failed to load Mojang profile textures",
    )
    .await?;

    let b64_val = sess
        .get("properties")
        .and_then(|p| p.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|prop| prop.get("name").and_then(|n| n.as_str()) == Some("textures"))
        })
        .and_then(|prop| prop.get("value"))
        .and_then(|v| v.as_str())
        .ok_or("This Mojang account has no custom textures")?;

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(b64_val.trim())
        .map_err(|e| format!("Invalid texture payload: {e}"))?;
    let tex_json: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|e| format!("Invalid texture JSON: {e}"))?;

    let skin_url = tex_json
        .pointer("/textures/SKIN/url")
        .and_then(|v| v.as_str())
        .map(|s| s.replacen("http://", "https://", 1))
        .filter(|u| crate::skin_sync::is_allowed_cdn_url(u))
        .ok_or("No valid Mojang skin texture found for that player")?;
    let model = tex_json
        .pointer("/textures/SKIN/metadata/model")
        .and_then(|v| v.as_str())
        .map(|m| if m == "slim" { "slim" } else { "classic" }.to_string());

    let skin_bytes = mojang::fetch_bytes_retry(&skin_url, "Failed to download skin", MAX_TEXTURE_BYTES).await?;
    apply_skin_bytes(
        &clean_acc,
        &skin_bytes,
        Some(canonical_name.clone()),
        None,
        model,
        true,
    )?;

    if let Some(cape_url_raw) = tex_json.pointer("/textures/CAPE/url").and_then(|v| v.as_str()) {
        let cape_url = cape_url_raw.replacen("http://", "https://", 1);
        if crate::skin_sync::is_allowed_cdn_url(&cape_url) {
            if let Ok(cape_bytes) =
                mojang::fetch_bytes_retry(&cape_url, "Failed to download cape", MAX_TEXTURE_BYTES).await
            {
                let _ = apply_cape_bytes(
                    &clean_acc,
                    &cape_bytes,
                    Some(format!("{canonical_name} Cape")),
                    None,
                    true,
                );
            }
        }
    }

    Ok(build_wardrobe_state(&clean_acc))
}

#[tauri::command]
pub fn skin_texture(name: String) -> Option<String> {
    let bytes = get_skin_bytes(&name)?;
    Some(to_png_data_url(&bytes))
}

// ---- Online Community Skin & Cape Catalog (Laby.net / Mojang CDN) ----

static ONLINE_SKIN_CACHE: OnceLock<Mutex<HashMap<String, (std::time::Instant, serde_json::Value)>>> =
    OnceLock::new();
const ONLINE_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(120);

fn online_cache() -> &'static Mutex<HashMap<String, (std::time::Instant, serde_json::Value)>> {
    ONLINE_SKIN_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn validate_hex_hash(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if !(16..=64).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid texture hash".into());
    }
    Ok(trimmed)
}

fn url_encode_q(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn humanize_texture_title(item: &serde_json::Value, fallback_prefix: &str, hash: &str) -> String {
    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(arr) = item.get("top_tags").and_then(|v| v.as_array()) {
        let picked: Vec<&str> = arr
            .iter()
            .filter_map(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("labymod"))
            .take(2)
            .collect();
        if !picked.is_empty() {
            return picked.join(" · ");
        }
    }
    if let Some(tags) = item.get("tags").and_then(|v| v.as_str()) {
        let words: Vec<&str> = tags
            .split_whitespace()
            .filter(|w| !w.eq_ignore_ascii_case("labymod"))
            .take(2)
            .collect();
        if !words.is_empty() {
            return words.join(" ");
        }
    }
    format!("{fallback_prefix} #{}", &hash[..6.min(hash.len())])
}

#[tauri::command]
pub async fn search_online_skins(
    query: Option<String>,
    order: Option<String>,
    offset: Option<u32>,
) -> Result<serde_json::Value, String> {
    let q = query.unwrap_or_default();
    let q_trim = q.trim();
    let ord = match order.as_deref() {
        Some("LATEST") => "LATEST",
        _ => "MOST_USED",
    };
    let off = offset.unwrap_or(0);
    let cache_key = format!("skin:{ord}:{off}:{}", q_trim.to_ascii_lowercase());

    if let Ok(guard) = online_cache().lock() {
        if let Some((ts, val)) = guard.get(&cache_key) {
            if ts.elapsed() < ONLINE_CACHE_TTL {
                return Ok(val.clone());
            }
        }
    }

    let mut url = format!("https://laby.net/api/v3/search/textures/skin?order={ord}&offset={off}");
    if !q_trim.is_empty() {
        url.push_str("&input=");
        url.push_str(&url_encode_q(q_trim));
    }

    let raw: serde_json::Value = mojang::fetch_json_retry(&url, "Could not load online skins").await?;
    let arr = raw
        .get("results")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();

    let mut items = Vec::with_capacity(arr.len());
    for it in &arr {
        let Some(raw_hash) = it.get("image_hash").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(hash) = validate_hex_hash(raw_hash) else {
            continue;
        };
        let slim = it.get("slim").and_then(|v| v.as_bool()).unwrap_or(false);
        let uses = it.get("use_count").and_then(|v| v.as_u64()).unwrap_or(0);
        let name = humanize_texture_title(it, "Skin", &hash);
        items.push(serde_json::json!({
            "id": hash,
            "name": name,
            "model": if slim { "slim" } else { "classic" },
            "uses": uses,
            "preview_url": format!("https://laby.net/api/v3/render/skin/{hash}.png?width=150&height=220&shadowBlur=true"),
            "texture_url": format!("https://texture.laby.net/{hash}.png")
        }));
    }

    let out = serde_json::json!({
        "items": items,
        "has_more": arr.len() >= 20
    });
    if let Ok(mut guard) = online_cache().lock() {
        if guard.len() > 80 {
            guard.clear();
        }
        guard.insert(cache_key, (std::time::Instant::now(), out.clone()));
    }
    Ok(out)
}

#[tauri::command]
pub async fn search_online_capes(
    query: Option<String>,
    kind: Option<String>,
    offset: Option<u32>,
) -> Result<serde_json::Value, String> {
    let q = query.unwrap_or_default();
    let q_trim = q.trim();
    let endpoint = match kind.as_deref() {
        Some("community") => "cloak",
        _ => "cape",
    };
    let off = offset.unwrap_or(0);
    let cache_key = format!("cape:{endpoint}:{off}:{}", q_trim.to_ascii_lowercase());

    if let Ok(guard) = online_cache().lock() {
        if let Some((ts, val)) = guard.get(&cache_key) {
            if ts.elapsed() < ONLINE_CACHE_TTL {
                return Ok(val.clone());
            }
        }
    }

    let mut url = format!(
        "https://laby.net/api/v3/search/textures/{endpoint}?order=MOST_USED&offset={off}"
    );
    if !q_trim.is_empty() {
        url.push_str("&input=");
        url.push_str(&url_encode_q(q_trim));
    }

    let raw: serde_json::Value = mojang::fetch_json_retry(&url, "Could not load online capes").await?;
    let arr = raw
        .get("results")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();

    let mut items = Vec::with_capacity(arr.len());
    for it in &arr {
        let Some(raw_hash) = it.get("image_hash").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(hash) = validate_hex_hash(raw_hash) else {
            continue;
        };
        let uses = it.get("use_count").and_then(|v| v.as_u64()).unwrap_or(0);
        let name = humanize_texture_title(it, "Cape", &hash);
        items.push(serde_json::json!({
            "id": hash,
            "name": name,
            "uses": uses,
            "preview_url": format!("https://laby.net/api/v3/render/cape/{hash}.png?width=140&height=200"),
            "texture_url": format!("https://texture.laby.net/{hash}.png")
        }));
    }

    let out = serde_json::json!({
        "items": items,
        "has_more": arr.len() >= 20
    });
    if let Ok(mut guard) = online_cache().lock() {
        if guard.len() > 80 {
            guard.clear();
        }
        guard.insert(cache_key, (std::time::Instant::now(), out.clone()));
    }
    Ok(out)
}

#[tauri::command]
pub async fn equip_online_texture(
    name: String,
    kind: String,
    hash: String,
    label: Option<String>,
    model: Option<String>,
) -> Result<serde_json::Value, String> {
    let clean = auth::validate_player_name(&name)?;
    let clean_hash = validate_hex_hash(&hash)?;
    let url = format!("https://texture.laby.net/{clean_hash}.png");
    let bytes = mojang::fetch_bytes_retry(&url, "Could not download texture", MAX_TEXTURE_BYTES).await?;
    if kind == "cape" {
        apply_cape_bytes(
            &clean,
            &bytes,
            label,
            Some(format!("online-{clean_hash}")),
            false,
        )
    } else {
        apply_skin_bytes(
            &clean,
            &bytes,
            label,
            Some(format!("online-{clean_hash}")),
            model,
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_png(w: u32, h: u32, alpha_54_20: u8) -> Vec<u8> {
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let idx = (y * (w as usize) + x) * 4;
                rgba[idx] = 120;
                rgba[idx + 1] = 180;
                rgba[idx + 2] = 240;
                rgba[idx + 3] = 255;
            }
        }
        if w == 64 && h == 64 {
            for y in 20..32 {
                for x in 54..56 {
                    rgba[(y * 64 + x) * 4 + 3] = alpha_54_20;
                }
            }
        }
        encode_png_rgba(w, h, &rgba).unwrap()
    }

    #[test]
    fn validates_skin_and_detects_slim_vs_classic() {
        let slim = make_solid_png(64, 64, 0);
        let classic = make_solid_png(64, 64, 255);
        assert_eq!(validate_skin_png(&slim).unwrap(), (64, 64, "slim".into()));
        assert_eq!(validate_skin_png(&classic).unwrap(), (64, 64, "classic".into()));
    }

    #[test]
    fn pads_22x17_cape_to_64x32() {
        let small = make_solid_png(22, 17, 255);
        let (w, h, norm) = validate_and_normalize_cape_png(&small).unwrap();
        assert_eq!((w, h), (64, 32));
        let (dw, dh, _) = decode_png_rgba(&norm).unwrap();
        assert_eq!((dw, dh), (64, 32));
    }

    #[tokio::test]
    async fn local_skin_server_serves_textures_and_enforces_telemetry_auth() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let acc = auth::offline_account("BridgeTester");
        let tmp = std::env::temp_dir().join("snowy-bridge-kill-test");
        let _ = std::fs::create_dir_all(&tmp);
        let off_settings = store::Settings {
            bridge_enabled: false,
            ..Default::default()
        };
        assert!(
            prepare_skin_agent(&acc, &tmp, &off_settings, "1.21.11")
                .await
                .unwrap()
                .is_none(),
            "bridge_enabled=false must emit zero -javaagent"
        );

        let srv = ensure_local_skin_server().await.unwrap();

        // 0. Registered texture is served over loopback
        let png = make_solid_png(64, 64, 0);
        let hash = sha256_hex(&png);
        srv.textures.write().unwrap().insert(hash.clone(), png.clone());
        let mut tex_sock = tokio::net::TcpStream::connect(("127.0.0.1", srv.port))
            .await
            .unwrap();
        let tex_req = format!("GET /{}/texture/{hash} HTTP/1.1\r\nHost: localhost\r\n\r\n", srv.token);
        tex_sock.write_all(tex_req.as_bytes()).await.unwrap();
        let mut tex_resp = Vec::new();
        tex_sock.read_to_end(&mut tex_resp).await.unwrap();
        let tex_sep = tex_resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        assert!(String::from_utf8_lossy(&tex_resp[..tex_sep]).starts_with("HTTP/1.1 200 OK"));
        assert_eq!(&tex_resp[tex_sep + 4..], png.as_slice());

        let body = r#"{"fps":144.5,"fps_1pct_low":110.0,"heap_used_mb":900,"heap_max_mb":4096}"#;

        // 1. Missing X-Snowy-Secret must be rejected with 403
        let req_unauth = format!(
            "POST /{}/telemetry HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.token, srv.port, body.len(), body
        );
        let mut sock_unauth = tokio::net::TcpStream::connect(("127.0.0.1", srv.port))
            .await
            .unwrap();
        sock_unauth.write_all(req_unauth.as_bytes()).await.unwrap();
        let mut resp_unauth = Vec::new();
        sock_unauth.read_to_end(&mut resp_unauth).await.unwrap();
        assert!(
            String::from_utf8_lossy(&resp_unauth).starts_with("HTTP/1.1 403"),
            "missing X-Snowy-Secret must return 403"
        );

        // 2. Malformed JSON with valid secret must return 400
        let bad_body = "{not-json";
        let req_bad = format!(
            "POST /{}/telemetry HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Snowy-Secret: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.token, srv.port, srv.secret, bad_body.len(), bad_body
        );
        let mut sock_bad = tokio::net::TcpStream::connect(("127.0.0.1", srv.port))
            .await
            .unwrap();
        sock_bad.write_all(req_bad.as_bytes()).await.unwrap();
        let mut resp_bad = Vec::new();
        sock_bad.read_to_end(&mut resp_bad).await.unwrap();
        assert!(
            String::from_utf8_lossy(&resp_bad).starts_with("HTTP/1.1 400"),
            "malformed telemetry JSON must return 400"
        );

        // 3. Valid secret + valid JSON succeeds with 200
        let req = format!(
            "POST /{}/telemetry HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Snowy-Secret: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.token, srv.port, srv.secret, body.len(), body
        );
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", srv.port))
            .await
            .unwrap();
        sock.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        sock.read_to_end(&mut resp).await.unwrap();
        let sep = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let hdr = String::from_utf8_lossy(&resp[..sep]);
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        let json: serde_json::Value = serde_json::from_slice(&resp[sep + 4..]).unwrap();
        assert!(json.get("skinGen").and_then(|v| v.as_u64()).unwrap_or(0) >= 1);

        // 4. GET /session without X-Snowy-Secret must return 403; with secret succeeds and never leaks secret
        let req_sess_unauth = format!(
            "GET /{}/session HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
            srv.token, srv.port
        );
        let mut s_unauth = tokio::net::TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap();
        s_unauth.write_all(req_sess_unauth.as_bytes()).await.unwrap();
        let mut r_unauth = Vec::new();
        s_unauth.read_to_end(&mut r_unauth).await.unwrap();
        assert!(
            String::from_utf8_lossy(&r_unauth).starts_with("HTTP/1.1 403"),
            "GET /session without X-Snowy-Secret must return 403"
        );

        let req_sess_ok = format!(
            "GET /{}/session HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Snowy-Secret: {}\r\nConnection: close\r\n\r\n",
            srv.token, srv.port, srv.secret
        );
        let mut s_ok = tokio::net::TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap();
        s_ok.write_all(req_sess_ok.as_bytes()).await.unwrap();
        let mut r_ok = Vec::new();
        s_ok.read_to_end(&mut r_ok).await.unwrap();
        let sep_s = r_ok.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        assert!(String::from_utf8_lossy(&r_ok[..sep_s]).starts_with("HTTP/1.1 200 OK"));
        let sess_json: serde_json::Value = serde_json::from_slice(&r_ok[sep_s + 4..]).unwrap();
        assert!(
            sess_json.get("secret").is_none(),
            "GET /session must never echo X-Snowy-Secret"
        );
    }

    #[test]
    fn decode_png_rgba_rejects_zero_and_oversized_dimensions() {
        let make_fake_ihdr = |w: u32, h: u32| -> Vec<u8> {
            let mut b = Vec::from(&[137u8, 80, 78, 71, 13, 10, 26, 10][..]);
            b.extend_from_slice(&13u32.to_be_bytes());
            b.extend_from_slice(b"IHDR");
            b.extend_from_slice(&w.to_be_bytes());
            b.extend_from_slice(&h.to_be_bytes());
            b.extend_from_slice(&[8, 6, 0, 0, 0]);
            b.extend_from_slice(&[0, 0, 0, 0]);
            b
        };
        assert!(decode_png_rgba(&make_fake_ihdr(0, 64)).is_none());
        assert!(decode_png_rgba(&make_fake_ihdr(64, 0)).is_none());
        assert!(decode_png_rgba(&make_fake_ihdr(65536, 65536)).is_none());
    }
}
