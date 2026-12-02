use crate::{mojang, store};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_WALLPAPER_BYTES: usize = 16 * 1024 * 1024;
static WALLPAPER_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone)]
pub struct WallpaperMeta {
    pub id: String,
    pub name: String,
    pub ext: String,
    pub mime: String,
    pub added_at: u64,
}

fn wallpapers_dir() -> PathBuf {
    store::root().join("wallpapers")
}

fn wallpapers_manifest() -> PathBuf {
    wallpapers_dir().join("wallpapers.json")
}

fn detect_image_format(bytes: &[u8]) -> Result<(&'static str, &'static str), String> {
    if bytes.is_empty() || bytes.len() > MAX_WALLPAPER_BYTES {
        return Err("Wallpaper image must be under 16 MB".into());
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Ok(("png", "image/png"));
    }
    if bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF] {
        return Ok(("jpg", "image/jpeg"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok(("webp", "image/webp"));
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Ok(("gif", "image/gif"));
    }
    Err("Unsupported image format - use PNG, JPG, WebP, or GIF".into())
}

#[tauri::command]
pub fn list_custom_wallpapers() -> Vec<WallpaperMeta> {
    let _g = WALLPAPER_LOCK.lock().ok();
    let list: Vec<WallpaperMeta> = store::read_json(&wallpapers_manifest()).unwrap_or_default();
    list.into_iter()
        .filter(|w| wallpapers_dir().join(format!("{}.{}", w.id, w.ext)).is_file())
        .collect()
}

#[tauri::command]
pub async fn upload_custom_wallpaper() -> Result<Option<WallpaperMeta>, String> {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Select custom wallpaper image")
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        .pick_file()
        .await;
    let Some(handle) = picked else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let bytes = store::read_file_bounded(&path, MAX_WALLPAPER_BYTES)?;
        let (ext, mime) = detect_image_format(&bytes)?;
        let mut h = Sha256::new();
        h.update(&bytes);
        let id = format!("wp-{}", &hex::encode(h.finalize())[..12]);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Custom Backdrop".into());
        let dest = wallpapers_dir().join(format!("{id}.{ext}"));
        store::write_bytes_atomic(&dest, &bytes)?;

        let added_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let item = WallpaperMeta {
            id: id.clone(),
            name,
            ext: ext.to_string(),
            mime: mime.to_string(),
            added_at,
        };

        let _g = WALLPAPER_LOCK.lock().ok();
        let mut list: Vec<WallpaperMeta> = store::read_json(&wallpapers_manifest()).unwrap_or_default();
        list.retain(|w| w.id != id);
        list.insert(0, item.clone());
        store::write_json(&wallpapers_manifest(), &list)?;
        Ok(Some(item))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_custom_wallpaper_data(id: String) -> Result<String, String> {
    mojang::validate_single_segment(&id)?;
    let list = list_custom_wallpapers();
    let meta = list
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| "Wallpaper not found".to_string())?;
    mojang::validate_single_segment(&meta.ext)?;
    let path = wallpapers_dir().join(format!("{}.{}", meta.id, meta.ext));
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    Ok(format!(
        "data:{};base64,{}",
        meta.mime,
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[tauri::command]
pub fn delete_custom_wallpaper(id: String) -> Result<bool, String> {
    mojang::validate_single_segment(&id)?;
    let _g = WALLPAPER_LOCK.lock().ok();
    let mut list: Vec<WallpaperMeta> = store::read_json(&wallpapers_manifest()).unwrap_or_default();
    let mut removed = false;
    list.retain(|w| {
        if w.id == id {
            if mojang::validate_single_segment(&w.ext).is_ok() {
                let p = wallpapers_dir().join(format!("{}.{}", w.id, w.ext));
                let _ = std::fs::remove_file(p);
            }
            removed = true;
            false
        } else {
            true
        }
    });
    if removed {
        store::write_json(&wallpapers_manifest(), &list)?;
    }
    Ok(removed)
}
