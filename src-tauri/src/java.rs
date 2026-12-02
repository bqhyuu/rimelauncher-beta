use crate::mojang;
use crate::store;
use std::fs;
use std::path::{Path, PathBuf};

pub fn required_major(child: &mojang::VersionJson, parents: &[mojang::VersionJson]) -> u32 {
    child
        .java_version
        .as_ref()
        .map(|j| j.major_version)
        .or_else(|| {
            parents
                .iter()
                .find_map(|p| p.java_version.as_ref().map(|j| j.major_version))
        })
        .unwrap_or(8)
}

pub fn temurin_dir(major: u32) -> PathBuf {
    store::root().join("javas").join(format!("temurin-{major}"))
}

/// Map Rust's `std::env::consts::OS` to Adoptium API's `os` parameter.
/// Adoptium expects `mac` (NOT `macos`), `linux`, or `windows`.
pub fn adoptium_os(os: &str) -> &str {
    match os {
        "macos" => "mac",
        other => other,
    }
}

/// Candidate Adoptium architectures to try in order.
/// On Apple Silicon (macOS aarch64), older Java majors like Java 8 have no native
/// arm64 JRE on Adoptium - fall back to x64 (runs via Rosetta 2).
pub fn adoptium_arch_candidates(os: &str, arch: &str) -> Vec<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => vec!["aarch64", "x64"],
        (_, "aarch64") => vec!["aarch64"],
        _ => vec!["x64"],
    }
}

const MAX_JRE_UNPACK_BYTES: u64 = 600 * 1024 * 1024;
const MAX_JRE_ENTRIES: usize = 16_384;

pub fn find_java_in_dir(dir: &Path, depth: u32) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    /* Match both `java` (Linux/macOS - including Contents/Home/bin/java) and `java.exe` (Windows). */
    for name in ["java", "java.exe"] {
        let java = dir.join("bin").join(name);
        if let Ok(meta) = fs::symlink_metadata(&java) {
            if meta.is_file() {
                return Some(java);
            }
        }
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if ft.is_dir() && !ft.is_symlink() {
                if let Some(p) = find_java_in_dir(&e.path(), depth + 1) {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn safe_extract_zip(file: fs::File, dest_dir: &Path) -> Result<(), String> {
    use std::io::Read as _;
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let canon_dest = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Failed to open Java zip: {e}"))?;
    if zip.len() > MAX_JRE_ENTRIES {
        return Err("Java zip archive contains too many entries".into());
    }
    let mut total_bytes: u64 = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| format!("Corrupt zip entry: {e}"))?;
        if entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("Unsafe path in Java zip archive".into());
        };
        let out_path = canon_dest.join(&rel);
        if entry.is_dir() {
            let _ = ensure_parent_within_dest(&canon_dest, &out_path)?;
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err("Refusing directory over existing symlink".into());
                }
            }
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else if entry.is_file() {
            let _ = ensure_parent_within_dest(&canon_dest, &out_path)?;
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err("Refusing file write through existing symlink".into());
                }
            }
            let mut out = fs::File::create(&out_path).map_err(|e| e.to_string())?;
            let rem = MAX_JRE_UNPACK_BYTES.saturating_sub(total_bytes);
            let mut bounded = entry.take(rem + 1);
            let written = std::io::copy(&mut bounded, &mut out).map_err(|e| e.to_string())?;
            total_bytes = total_bytes.saturating_add(written);
            if total_bytes > MAX_JRE_UNPACK_BYTES {
                return Err("Java archive exceeded maximum unpacked size".into());
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn normalize_within_base(base: &Path, joined: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut norm = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::Prefix(p) => norm.push(p.as_os_str()),
            Component::RootDir => norm.push(c.as_os_str()),
            Component::CurDir => {}
            Component::Normal(s) => norm.push(s),
            Component::ParentDir => {
                if !norm.pop() {
                    return None;
                }
            }
        }
    }
    if norm.starts_with(base) {
        Some(norm)
    } else {
        None
    }
}

fn ensure_parent_within_dest(canon_dest: &Path, out_path: &Path) -> Result<PathBuf, String> {
    let parent = out_path.parent().unwrap_or(canon_dest);
    // Reject if any existing component along `parent` (relative to canon_dest) is a symlink.
    let mut cur = canon_dest.to_path_buf();
    if let Ok(rel_parent) = parent.strip_prefix(canon_dest) {
        for comp in rel_parent.components() {
            if let std::path::Component::Normal(seg) = comp {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if meta.file_type().is_symlink() {
                        return Err("Refusing archive entry traversing symlink".into());
                    }
                }
            }
        }
    }
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let canon_parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
    if !canon_parent.starts_with(canon_dest) {
        return Err("Refusing archive entry escaping destination directory".into());
    }
    Ok(canon_parent)
}

fn safe_extract_targz(file: fs::File, dest_dir: &Path) -> Result<(), String> {
    use std::io::Read as _;
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let canon_dest = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut ar = tar::Archive::new(gz);
    ar.set_preserve_permissions(true);
    ar.set_unpack_xattrs(false);
    let mut total_bytes: u64 = 0;
    let mut entry_count: usize = 0;
    let entries = ar.entries().map_err(|e| format!("Failed to read Java tar: {e}"))?;
    for raw_entry in entries {
        entry_count += 1;
        if entry_count > MAX_JRE_ENTRIES {
            return Err("Java tar archive contains too many entries".into());
        }
        let mut entry = raw_entry.map_err(|e| format!("Corrupt tar entry: {e}"))?;
        let rel = entry
            .path()
            .map_err(|e| format!("Invalid tar path: {e}"))?
            .into_owned();
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
        {
            return Err("Unsafe path in Java tar archive".into());
        }
        let out_path = canon_dest.join(&rel);
        let etype = entry.header().entry_type();
        if etype.is_dir() {
            let _ = ensure_parent_within_dest(&canon_dest, &out_path)?;
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err("Refusing directory over existing symlink".into());
                }
            }
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else if etype.is_file() {
            let _ = ensure_parent_within_dest(&canon_dest, &out_path)?;
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err("Refusing file write through existing symlink".into());
                }
            }
            #[cfg(unix)]
            let mode = entry.header().mode().unwrap_or(0o644);
            let mut out = fs::File::create(&out_path).map_err(|e| e.to_string())?;
            let rem = MAX_JRE_UNPACK_BYTES.saturating_sub(total_bytes);
            let mut bounded = (&mut entry).take(rem + 1);
            let written = std::io::copy(&mut bounded, &mut out).map_err(|e| e.to_string())?;
            total_bytes = total_bytes.saturating_add(written);
            if total_bytes > MAX_JRE_UNPACK_BYTES {
                return Err("Java archive exceeded maximum unpacked size".into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if mode & 0o111 != 0 {
                    let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
                }
            }
        } else if etype.is_symlink() {
            #[cfg(unix)]
            if let Ok(Some(link_target)) = entry.link_name() {
                if link_target.is_absolute() {
                    return Err("Refusing absolute symlink in Java archive".into());
                }
                let canon_parent = ensure_parent_within_dest(&canon_dest, &out_path)?;
                if normalize_within_base(&canon_dest, &canon_parent.join(&link_target)).is_none() {
                    return Err("Refusing escaping symlink in Java archive".into());
                }
                if fs::symlink_metadata(&out_path).is_ok() {
                    let _ = fs::remove_file(&out_path);
                }
                let _ = std::os::unix::fs::symlink(&link_target, &out_path);
            }
        }
    }
    Ok(())
}

async fn resolve_temurin_asset(major: u32, os: &str, arch: &str) -> Result<(String, String), String> {
    let api_os = adoptium_os(os);
    let mut last_err = format!("Temurin for Java {major} not found");
    for candidate_arch in adoptium_arch_candidates(os, arch) {
        let url = format!(
            "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={candidate_arch}&image_type=jre&os={api_os}&vendor=eclipse"
        );
        match mojang::fetch_json_retry::<Vec<serde_json::Value>>(
            &url,
            &format!("Failed to load the Temurin Java {major} list"),
        )
        .await
        {
            Ok(items) => {
                if let Some(pkg) = items
                    .first()
                    .and_then(|i| i.get("binary"))
                    .and_then(|b| b.get("package"))
                {
                    let link = pkg.get("link").and_then(|l| l.as_str());
                    let checksum = pkg.get("checksum").and_then(|c| c.as_str());
                    if let (Some(link), Some(checksum)) = (link, checksum) {
                        mojang::validate_https_url(link)?;
                        mojang::validate_hex_hash(checksum, 64)?;
                        return Ok((link.to_string(), checksum.to_ascii_lowercase()));
                    }
                }
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub async fn ensure_java<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    major: u32,
) -> Result<PathBuf, String> {
    let dir = temurin_dir(major);
    if let Some(p) = find_java_in_dir(&dir, 0) {
        return Ok(p);
    }
    store::emit_progress(
        app,
        "java",
        2,
        100,
        &format!("Resolving Java {major}…"),
    );
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let (link, expected_sha256) = resolve_temurin_asset(major, os, arch).await?;
    let archive_ext = if os == "windows" { "zip" } else { "tar.gz" };
    let archive = dir.join(format!("temurin.{archive_ext}"));
    mojang::download_file(
        app,
        &link,
        &archive,
        "java",
        &format!("Java {major}"),
        None,
    )
    .await?;
    store::emit_progress(
        app,
        "java",
        92,
        100,
        &format!("Checking Java {major} (SHA-256)…"),
    );
    let actual_sha256 = mojang::sha256_of(&archive).ok_or("Failed to hash Java archive")?;
    if actual_sha256 != expected_sha256 {
        let _ = fs::remove_file(&archive);
        return Err(format!("Java {major} SHA-256 verification failed"));
    }
    store::emit_progress(
        app,
        "java",
        96,
        100,
        &format!("Extracting Java {major}…"),
    );
    let stage_dir = store::root().join("javas").join(format!("temurin-{major}.extracting"));
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| e.to_string())?;
    let f = fs::File::open(&archive).map_err(|e| e.to_string())?;
    let unpack_res = if os == "windows" {
        safe_extract_zip(f, &stage_dir)
    } else {
        safe_extract_targz(f, &stage_dir)
    };
    let _ = fs::remove_file(&archive);
    if let Err(e) = unpack_res {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(e);
    }
    if find_java_in_dir(&stage_dir, 0).is_none() {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err("java binary not found after extraction".into());
    }
    let _ = fs::remove_dir_all(&dir);
    fs::rename(&stage_dir, &dir).map_err(|e| {
        let _ = fs::remove_dir_all(&stage_dir);
        e.to_string()
    })?;
    let bin = find_java_in_dir(&dir, 0).ok_or_else(|| "java not found after extraction".to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::symlink_metadata(&bin) {
            if meta.is_file() {
                let mut perms = meta.permissions();
                if perms.mode() & 0o111 == 0 {
                    perms.set_mode(perms.mode() | 0o755);
                    let _ = fs::set_permissions(&bin, perms);
                }
            }
        }
    }
    store::emit_progress(app, "java", 1, 1, &format!("Java {major} ready"));
    Ok(bin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adoptium_os_maps_macos_to_mac() {
        assert_eq!(adoptium_os("macos"), "mac");
        assert_eq!(adoptium_os("linux"), "linux");
        assert_eq!(adoptium_os("windows"), "windows");
    }

    #[test]
    fn apple_silicon_falls_back_to_rosetta_x64() {
        assert_eq!(adoptium_arch_candidates("macos", "aarch64"), vec!["aarch64", "x64"]);
        assert_eq!(adoptium_arch_candidates("macos", "x86_64"), vec!["x64"]);
        assert_eq!(adoptium_arch_candidates("linux", "aarch64"), vec!["aarch64"]);
    }

    #[cfg(unix)]
    #[test]
    fn safe_extract_targz_blocks_symlink_chain_escape() {
        let base = std::env::temp_dir().join(format!("snowy-tarslip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dest = base.join("dest");
        fs::create_dir_all(&dest).unwrap();

        let tar_path = base.join("evil.tar.gz");
        {
            let f = fs::File::create(&tar_path).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
            let mut builder = tar::Builder::new(enc);

            let mut dir_hdr = tar::Header::new_gnu();
            dir_hdr.set_entry_type(tar::EntryType::Directory);
            dir_hdr.set_size(0);
            dir_hdr.set_mode(0o755);
            dir_hdr.set_cksum();
            builder.append_data(&mut dir_hdr, "a/b", std::io::empty()).unwrap();

            let mut s1 = tar::Header::new_gnu();
            s1.set_entry_type(tar::EntryType::Symlink);
            s1.set_size(0);
            s1.set_mode(0o777);
            builder.append_link(&mut s1, "a/b/s1", "../..").unwrap();

            let mut s2 = tar::Header::new_gnu();
            s2.set_entry_type(tar::EntryType::Symlink);
            s2.set_size(0);
            s2.set_mode(0o777);
            builder.append_link(&mut s2, "a/b/s1/s2", "../..").unwrap();

            let payload = b"escaped";
            let mut fh = tar::Header::new_gnu();
            fh.set_entry_type(tar::EntryType::Regular);
            fh.set_size(payload.len() as u64);
            fh.set_mode(0o644);
            fh.set_cksum();
            builder.append_data(&mut fh, "s2/pwn.txt", &payload[..]).unwrap();
            builder.finish().unwrap();
        }

        let res = safe_extract_targz(fs::File::open(&tar_path).unwrap(), &dest);
        let escaped = base.join("pwn.txt");
        let leaked = escaped.exists();
        let _ = fs::remove_dir_all(&base);
        assert!(res.is_err(), "symlink chain escape must be rejected");
        assert!(!leaked, "file must never be written outside dest_dir");
    }
}
