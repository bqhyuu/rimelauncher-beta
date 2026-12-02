use crate::store;
pub fn dir_for(ptype: &str) -> std::path::PathBuf {
    store::content_dir_for(canonical_ptype(ptype))
}
pub fn list(ptype: &str) -> Vec<String> {
    let ptype = canonical_ptype(ptype);
    let ext = match ptype {
        "resourcepack" => ".zip",
        "shaderpack" => ".zip",
        _ => ".jar",
    };
    let dir = dir_for(ptype);
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if !ft.is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if is_content(&name, ext) {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}
fn is_content(name: &str, ext: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(ext) || n.ends_with(&format!("{ext}.disabled"))
}
pub fn is_disabled(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".disabled")
}
pub fn enabled_name(name: &str) -> String {
    if is_disabled(name) {
        name[..name.len() - ".disabled".len()].to_string()
    } else {
        name.to_string()
    }
}
pub fn toggle(ptype: &str, filename: &str) -> Result<String, String> {
    let ptype = canonical_ptype(ptype);
    validate_name(filename)?;
    let dir = dir_for(ptype);
    let target = if is_disabled(filename) {
        enabled_name(filename)
    } else {
        format!("{filename}.disabled")
    };
    let dest = dir.join(&target);
    /* rename trên Unix ghi đè file có sẵn -> mất 1 mod + metadata. Từ chối
       thay vì âm thầm xoá dữ liệu của người dùng. */
    if std::fs::symlink_metadata(&dest).is_ok() {
        return Err(format!("'{target}' already exists - rename or remove it first"));
    }
    std::fs::rename(dir.join(filename), dest).map_err(|e| e.to_string())?;
    store::update_meta(|map| {
        if let Some(meta) = map.remove(&store::meta_key(ptype, filename)) {
            map.insert(store::meta_key(ptype, &target), meta);
        }
    });
    Ok(target)
}
/// Bật / tắt tất cả nội dung của một loại (mod / resourcepack / shaderpack).
pub fn toggle_all(ptype: &str, enable: bool) -> (u32, u32) {
    let ptype = canonical_ptype(ptype);
    let dir = dir_for(ptype);
    let mut changed = 0u32;
    let files = list(ptype);
    let total = files.len() as u32;
    let mut renamed_pairs: Vec<(String, String)> = Vec::new();
    for f in files {
        let should = if enable { is_disabled(&f) } else { !is_disabled(&f) };
        if !should {
            continue;
        }
        let target = if enable {
            enabled_name(&f)
        } else {
            format!("{f}.disabled")
        };
        if std::fs::symlink_metadata(dir.join(&target)).is_err()
            && std::fs::rename(dir.join(&f), dir.join(&target)).is_ok()
        {
            changed += 1;
            renamed_pairs.push((f, target));
        }
    }
    if !renamed_pairs.is_empty() {
        store::update_meta(|meta_map| {
            for (old_f, new_f) in &renamed_pairs {
                if let Some(meta) = meta_map.remove(&store::meta_key(ptype, old_f)) {
                    meta_map.insert(store::meta_key(ptype, new_f), meta);
                }
            }
        });
    }
    (changed, total)
}
/// Fallback version từ tên file (shaderpack/resourcepack không có manifest
/// chuẩn) - tránh ô version trống trong Library và Browse báo sai.
fn version_from_filename(filename: &str) -> String {
    let s = enabled_name(filename);
    let stem = s
        .strip_suffix(".jar")
        .or_else(|| s.strip_suffix(".zip"))
        .unwrap_or(&s);
    let mc_hint = mc_version_from_filename(filename);
    let b = stem.as_bytes();
    let mut i = 0;
    let mut best = String::new();
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let mut tok = &stem[start..i];
            while tok.ends_with('.') {
                tok = &tok[..tok.len() - 1];
            }
            if tok.contains('.') && tok != mc_hint && tok.len() > best.len() {
                best = tok.to_string();
            }
        } else {
            i += 1;
        }
    }
    if best.is_empty() {
        mc_hint
    } else {
        best
    }
}

fn is_mc_token(tok: &str, explicit_prefix: bool) -> bool {
    let parts: Vec<&str> = tok.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 || parts[0] != "1" {
        return false;
    }
    let Ok(minor) = parts[1].parse::<u32>() else {
        return false;
    };
    let patch_ok = if parts.len() == 3 {
        parts[2] == "x" || parts[2] == "*" || parts[2].parse::<u32>().map(|p| p <= 12).unwrap_or(false)
    } else {
        true
    };
    if !patch_ok {
        return false;
    }
    if explicit_prefix {
        return (1..=30).contains(&minor);
    }
    if matches!(tok, "1.7.10" | "1.7.2" | "1.8.9" | "1.8.8" | "1.8") {
        return true;
    }
    (9..=28).contains(&minor)
}

/// Extract target Minecraft version from a jar/zip filename (handles modern + legacy 1.7.10/1.8.9/1.12.2/1.16.5/1.20.1).
pub(crate) fn mc_version_from_filename(filename: &str) -> String {
    let s = enabled_name(filename);
    let stem = s
        .strip_suffix(".jar")
        .or_else(|| s.strip_suffix(".zip"))
        .unwrap_or(&s);
    let lower = stem.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut explicit_hit = String::new();
    let mut plus_hit = String::new();
    let mut plain_hit = String::new();

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric() || lower[..i].ends_with("mc");
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b'x')
            {
                i += 1;
            }
            let next_ok = i >= bytes.len() || !bytes[i].is_ascii_alphanumeric();
            if !prev_ok || !next_ok {
                continue;
            }
            let mut tok = &lower[start..i];
            while tok.ends_with('.') {
                tok = &tok[..tok.len() - 1];
            }
            let prefix = &lower[..start];
            let has_mc_prefix = prefix.ends_with("mc")
                || prefix.ends_with("mc-")
                || prefix.ends_with("mc_")
                || prefix.ends_with("minecraft-")
                || prefix.ends_with("minecraft_")
                || prefix.ends_with("for-mc-")
                || prefix.ends_with("for_mc_");
            let has_plus_prefix = prefix.ends_with('+');

            if has_mc_prefix && is_mc_token(tok, true) {
                explicit_hit = tok.to_string();
                break;
            } else if has_plus_prefix && is_mc_token(tok, true) && plus_hit.is_empty() {
                plus_hit = tok.to_string();
            } else if is_mc_token(tok, false) && plain_hit.is_empty() {
                plain_hit = tok.to_string();
            }
        } else {
            i += 1;
        }
    }

    if !explicit_hit.is_empty() {
        explicit_hit
    } else if !plus_hit.is_empty() {
        plus_hit
    } else {
        plain_hit
    }
}

fn mc_family(ver: &str) -> Option<(u32, u32)> {
    let mut it = ver.trim_start_matches(|c: char| !c.is_ascii_digit()).split('.');
    let major = it.next()?.parse::<u32>().ok()?;
    let minor = it
        .next()?
        .trim_end_matches(|c: char| !c.is_ascii_digit())
        .parse::<u32>()
        .ok()?;
    Some((major, minor))
}

/// Normalize Fabric/Quilt/Forge/NeoForge Minecraft dependency ranges into a clean display version.
pub(crate) fn clean_mc_version_spec(raw: &str, filename_hint: &str) -> String {
    let s = raw.trim();
    if s.is_empty() || s == "*" || s.contains("${") {
        return filename_hint.to_string();
    }
    let lower = s.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut versions: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b'x' || bytes[i] == b'*')
            {
                i += 1;
            }
            let tok = lower[start..i].trim_end_matches('.').replace('*', "x");
            if tok.ends_with(".0") && tok.matches('.').count() == 1 {
                // keep 1.20 as 1.20
            }
            if is_mc_token(&tok, true) {
                versions.push(tok.clone());
            } else if let Some(rest) = tok.strip_prefix("1.") {
                if rest.parse::<u32>().is_ok() {
                    versions.push(tok);
                }
            }
        } else {
            i += 1;
        }
    }

    if versions.is_empty() {
        return filename_hint.to_string();
    }

    let first = &versions[0];
    // Prefer exact filename hint when it belongs to the same 1.<minor> family (e.g. manifest ">=1.20" + filename "mc1.20.1")
    if !filename_hint.is_empty() && mc_family(first) == mc_family(filename_hint) {
        return filename_hint.to_string();
    }

    if versions.len() == 1 {
        if (s.starts_with('~') || s.starts_with(">=")) && first.matches('.').count() == 1 {
            return format!("{first}.x");
        }
        return first.clone();
    }

    let last = &versions[versions.len() - 1];
    let exclusive_upper = s.ends_with(')') || lower.contains(&format!("<{last}")) && !lower.contains(&format!("<={last}"));
    if exclusive_upper && mc_family(first) != mc_family(last) {
        return first.clone();
    }
    if first == last {
        first.clone()
    } else {
        format!("{first}-{last}")
    }
}

fn extract_fabric_quilt_mc(depends: Option<&serde_json::Value>, filename_hint: &str) -> String {
    let Some(dep) = depends else {
        return filename_hint.to_string();
    };
    match dep {
        serde_json::Value::Object(o) => {
            if let Some(mc) = o.get("minecraft") {
                match mc {
                    serde_json::Value::String(s) => clean_mc_version_spec(s, filename_hint),
                    serde_json::Value::Array(arr) => {
                        let joined: Vec<&str> = arr.iter().filter_map(|x| x.as_str()).collect();
                        clean_mc_version_spec(&joined.join(" "), filename_hint)
                    }
                    _ => filename_hint.to_string(),
                }
            } else {
                filename_hint.to_string()
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                if let serde_json::Value::Object(o) = item {
                    if o.get("id").and_then(|x| x.as_str()) == Some("minecraft") {
                        if let Some(vers) = o.get("versions") {
                            if let Some(s) = vers.as_str() {
                                return clean_mc_version_spec(s, filename_hint);
                            }
                            if let Some( list ) = vers.as_array() {
                                let joined: Vec<&str> = list.iter().filter_map(|x| x.as_str()).collect();
                                return clean_mc_version_spec(&joined.join(" "), filename_hint);
                            }
                        }
                    }
                }
            }
            filename_hint.to_string()
        }
        _ => filename_hint.to_string(),
    }
}

fn pack_format_mc(fmt: i64) -> &'static str {
    match fmt {
        1 => "1.6-1.8.9",
        2 => "1.9-1.10.2",
        3 => "1.11-1.12.2",
        4 => "1.13-1.14.4",
        5 => "1.15-1.16.1",
        6 => "1.16.2-1.16.5",
        7 => "1.17.x",
        8 => "1.18.x",
        9 => "1.19-1.19.2",
        11 | 12 => "1.19.3",
        13 => "1.19.4",
        15 => "1.20-1.20.1",
        18 => "1.20.2",
        22 => "1.20.3-1.20.4",
        31 | 32 => "1.20.5-1.20.6",
        34 => "1.21-1.21.1",
        42 => "1.21.2-1.21.3",
        46 => "1.21.4",
        55 => "1.21.5",
        _ => "",
    }
}

fn manifest_impl_version(zip: &mut zip::ZipArchive<std::fs::File>) -> String {
    let Some(mf) = read_zip_text(zip, "META-INF/MANIFEST.MF") else {
        return String::new();
    };
    for key in ["Implementation-Version:", "Specification-Version:"] {
        for line in mf.lines() {
            if let Some(rest) = line.trim().strip_prefix(key) {
                let v = rest.trim();
                if !v.is_empty() && !v.contains("${") {
                    return v.to_string();
                }
            }
        }
    }
    String::new()
}

fn resolve_mod_version(raw_ver: &str, zip: &mut zip::ZipArchive<std::fs::File>, filename: &str) -> String {
    let trimmed = raw_ver.trim();
    if !trimmed.is_empty() && !trimmed.contains("${") {
        return trimmed.to_string();
    }
    let mf_ver = manifest_impl_version(zip);
    if !mf_ver.is_empty() {
        return mf_ver;
    }
    version_from_filename(filename)
}

fn extract_meta_raw(ptype: &str, filename: &str) -> store::InstalledMeta {
    let fn_mc = mc_version_from_filename(filename);
    if ptype == "shaderpack" {
        let clean = enabled_name(filename);
        let base = clean.trim_end_matches(".zip").trim();
        return store::InstalledMeta {
            title: base.to_string(),
            version: version_from_filename(filename),
            mc_version: fn_mc,
            loader: "shader".into(),
            ..Default::default()
        };
    }
    let dir = dir_for(ptype);
    let path = dir.join(filename);
    let Ok(file) = std::fs::File::open(&path) else {
        return store::InstalledMeta::default();
    };
    let Ok(mut zip) = zip::ZipArchive::new(file) else {
        return store::InstalledMeta::default();
    };

    // fabric / quilt
    for manifest in ["fabric.mod.json", "quilt.mod.json"] {
        let parsed = read_zip_json(&mut zip, manifest);
        if let Some(v) = parsed {
            let quilt = manifest.starts_with("quilt");
            let root = if quilt {
                v.get("quilt_loader").cloned().unwrap_or(v.clone())
            } else {
                v.clone()
            };
            let meta_obj = root.get("metadata").cloned().unwrap_or(root.clone());
            let title = meta_obj
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let raw_version = root
                .get("version")
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let version = resolve_mod_version(raw_version, &mut zip, filename);
            let mc_version = extract_fabric_quilt_mc(root.get("depends"), &fn_mc);
            let description = meta_obj
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let mod_id = root
                .get("id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let authors = collect_authors(meta_obj.get("authors"));
            let icon_path = meta_obj
                .get("icon")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let mut icon_url = zip_icon(&mut zip, &icon_path);
            if icon_url.is_empty() {
                icon_url = builtin_icon(&mod_id).unwrap_or_default();
            }
            let depends = collect_depends(root.get("depends"));
            return store::InstalledMeta {
                title,
                icon_url,
                version,
                mc_version,
                authors,
                description,
                mod_id,
                loader: if quilt { "quilt".into() } else { "fabric".into() },
                depends,
            };
        }
    }

    // forge / neoforge (mods.toml)
    for manifest in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(text) = read_zip_text(&mut zip, manifest) {
            if let Some(m) = parse_mods_toml(&text) {
                let mut icon_url = zip_icon(&mut zip, &m.logo);
                if icon_url.is_empty() {
                    icon_url = builtin_icon(&m.mod_id).unwrap_or_default();
                }
                let version = resolve_mod_version(&m.version, &mut zip, filename);
                let mc_version = clean_mc_version_spec(&m.mc_range, &fn_mc);
                return store::InstalledMeta {
                    title: m.name,
                    icon_url,
                    version,
                    mc_version,
                    authors: m.authors,
                    description: m.description,
                    mod_id: m.mod_id,
                    loader: if manifest.contains("neoforge") {
                        "neoforge".into()
                    } else {
                        "forge".into()
                    },
                    depends: m.depends,
                };
            }
        }
    }

    // legacy mcmod.info (1.7.10 / 1.8.9 / 1.12.2)
    if let Some(v) = read_zip_json(&mut zip, "mcmod.info") {
        let first = v
            .get("modList")
            .and_then(|l| l.as_array())
            .and_then(|a| a.first())
            .cloned()
            .or_else(|| v.as_array().and_then(|a| a.first()).cloned());
        if let Some(m) = first {
            let title = m.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let raw_ver = m.get("version").and_then(|x| x.as_str()).unwrap_or("");
            let version = resolve_mod_version(raw_ver, &mut zip, filename);
            let raw_mc = m.get("mcversion").and_then(|x| x.as_str()).unwrap_or("");
            let mc_version = clean_mc_version_spec(raw_mc, &fn_mc);
            let description = m
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let mod_id = m.get("modid").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let authors = m
                .get("authorList")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let logo = m.get("logoFile").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let mut icon_url = zip_icon(&mut zip, &logo);
            if icon_url.is_empty() {
                icon_url = builtin_icon(&mod_id).unwrap_or_default();
            }
            return store::InstalledMeta {
                title,
                icon_url,
                version,
                mc_version,
                authors,
                description,
                mod_id,
                loader: "forge".into(),
                depends: Vec::new(),
            };
        }
    }

    // resourcepack / datapack
    if let Some(v) = read_zip_json(&mut zip, "pack.mcmeta") {
        let desc = match v.pointer("/pack/description") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Object(o)) => o
                .get("text")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        let fmt_num = v.pointer("/pack/pack_format").and_then(|x| x.as_i64());
        let pack_format = fmt_num.map(|n| format!("format {n}")).unwrap_or_default();
        let mc_version = if !fn_mc.is_empty() {
            fn_mc
        } else {
            fmt_num.map(pack_format_mc).unwrap_or("").to_string()
        };
        return store::InstalledMeta {
            title: desc,
            version: if pack_format.is_empty() { version_from_filename(filename) } else { pack_format },
            mc_version,
            loader: "pack".into(),
            ..Default::default()
        };
    }

    store::InstalledMeta {
        version: version_from_filename(filename),
        mc_version: fn_mc,
        ..Default::default()
    }
}

/// CustomSkinLoader's jar niệm id `customskinloader-bootstrap`, nên Library
/// hiện tên/icon của bootstrap - chuẩn hoá lại thành project chính thức.
const CSL_ICON: &str = "https://cdn.modrinth.com/data/idMHQ4n2/icon.png";
fn normalize_meta(m: &mut store::InstalledMeta) {
    let id = m.mod_id.to_ascii_lowercase();
    let title = m.title.to_ascii_lowercase();
    if id.contains("customskinloader") || title.contains("customskinloader") {
        m.mod_id = "customskinloader".into();
        m.title = "CustomSkinLoader".into();
        m.icon_url = CSL_ICON.into();
    }
    /* Native id khác slug Modrinth - map để Convert/Browse tìm đúng project. */
    if id == "ferritecore" { m.mod_id = "ferrite-core".into(); }
}

pub fn extract_meta(ptype: &str, filename: &str) -> store::InstalledMeta {
    let mut m = extract_meta_raw(ptype, filename);
    normalize_meta(&mut m);
    m
}

const MAX_ZIP_TEXT_BYTES: u64 = 512 * 1024;
const MAX_ZIP_ICON_BYTES: u64 = 512 * 1024;

pub fn canonical_ptype(ptype: &str) -> &'static str {
    match ptype {
        "resourcepack" => "resourcepack",
        "shaderpack" => "shaderpack",
        _ => "mod",
    }
}

fn read_zip_text(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    use std::io::Read;
    let f = zip.by_name(name).ok()?;
    let mut s = String::new();
    f.take(MAX_ZIP_TEXT_BYTES + 1).read_to_string(&mut s).ok()?;
    if (s.len() as u64) > MAX_ZIP_TEXT_BYTES {
        return None;
    }
    Some(s)
}

fn read_zip_json(
    zip: &mut zip::ZipArchive<std::fs::File>,
    name: &str,
) -> Option<serde_json::Value> {
    let s = read_zip_text(zip, name)?;
    serde_json::from_str::<serde_json::Value>(&s).ok()
}

fn zip_icon(zip: &mut zip::ZipArchive<std::fs::File>, path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let lower = path.to_ascii_lowercase();
    let mime = if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        /* Reject SVG and unknown formats from untrusted mod JARs. */
        return String::new();
    };
    use std::io::Read;
    let Ok(ic) = zip.by_name(path) else {
        return String::new();
    };
    let mut buf = Vec::new();
    if ic.take(MAX_ZIP_ICON_BYTES + 1).read_to_end(&mut buf).is_err()
        || buf.is_empty()
        || (buf.len() as u64) > MAX_ZIP_ICON_BYTES
    {
        return String::new();
    }
    format!("data:{mime};base64,{}", base64_encode(&buf))
}

fn collect_authors(v: Option<&serde_json::Value>) -> Vec<String> {
    let Some(v) = v else {
        return Vec::new();
    };
    match v {
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| match x {
                serde_json::Value::String(s) => Some(s.clone()),
                serde_json::Value::Object(o) => o
                    .get("name")
                    .and_then(|n| n.as_str())
                    .map(|s| s.to_string()),
                _ => None,
            })
            .collect(),
        serde_json::Value::String(s) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn collect_depends(v: Option<&serde_json::Value>) -> Vec<String> {
    let Some(serde_json::Value::Object(o)) = v else {
        return Vec::new();
    };
    o.keys()
        .filter(|k| {
            let k = k.as_str();
            k != "minecraft" && k != "java" && k != "fabricloader" && k != "fabric-api"
        })
        .cloned()
        .collect()
}

struct TomlMod {
    name: String,
    version: String,
    mc_range: String,
    description: String,
    mod_id: String,
    logo: String,
    authors: Vec<String>,
    depends: Vec<String>,
}

/// Minimal, dependency-free reader for the parts of `mods.toml` we care about.
fn parse_mods_toml(text: &str) -> Option<TomlMod> {
    let mut name = String::new();
    let mut version = String::new();
    let mut mc_range = String::new();
    let mut description = String::new();
    let mut mod_id = String::new();
    let mut logo = String::new();
    let mut authors = String::new();
    let mut depends: Vec<String> = Vec::new();
    let mut in_deps = false;
    let mut seen_first_mod = false;
    let mut cur_dep_id = String::new();
    let mut cur_dep_range = String::new();
    let mut cur_dep_mandatory = true;

    let flush_dep = |dep_id: &mut String,
                     dep_range: &mut String,
                     dep_mandatory: &mut bool,
                     mc_out: &mut String,
                     deps_out: &mut Vec<String>| {
        let id_lc = dep_id.to_ascii_lowercase();
        if id_lc == "minecraft" {
            if mc_out.is_empty() && !dep_range.is_empty() {
                *mc_out = dep_range.clone();
            }
        } else if !dep_id.is_empty()
            && *dep_mandatory
            && id_lc != "neoforge"
            && id_lc != "forge"
            && id_lc != "javafml"
            && id_lc != "lowcodefml"
        {
            deps_out.push(dep_id.clone());
        }
        dep_id.clear();
        dep_range.clear();
        *dep_mandatory = true;
    };

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("[[") {
            if in_deps {
                flush_dep(
                    &mut cur_dep_id,
                    &mut cur_dep_range,
                    &mut cur_dep_mandatory,
                    &mut mc_range,
                    &mut depends,
                );
            }
            in_deps = line.contains("dependencies");
            if line.contains("mods") && !in_deps {
                if seen_first_mod {
                    // stop reading [[mods]] fields from secondary sub-mods, keep scanning [[dependencies]]
                } else {
                    seen_first_mod = true;
                }
            }
            continue;
        }
        if line.starts_with('[') {
            if in_deps {
                flush_dep(
                    &mut cur_dep_id,
                    &mut cur_dep_range,
                    &mut cur_dep_mandatory,
                    &mut mc_range,
                    &mut depends,
                );
            }
            in_deps = false;
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v
            .split('#')
            .next()
            .unwrap_or(v)
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        if in_deps {
            match key {
                "modId" => cur_dep_id = val,
                "versionRange" => cur_dep_range = val,
                "mandatory" => cur_dep_mandatory = val != "false",
                _ => {}
            }
            continue;
        }
        match key {
            "modId" if mod_id.is_empty() => mod_id = val,
            "displayName" if name.is_empty() => name = val,
            "version" if version.is_empty() => version = val,
            "description" if description.is_empty() => description = val,
            "logoFile" if logo.is_empty() => logo = val,
            "authors" if authors.is_empty() => authors = val,
            _ => {}
        }
    }
    if in_deps {
        flush_dep(
            &mut cur_dep_id,
            &mut cur_dep_range,
            &mut cur_dep_mandatory,
            &mut mc_range,
            &mut depends,
        );
    }
    if name.is_empty() && mod_id.is_empty() {
        return None;
    }
    let authors = authors
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    Some(TomlMod {
        name,
        version,
        mc_range,
        description,
        mod_id,
        logo,
        authors,
        depends,
    })
}

fn builtin_icon(id: &str) -> Option<String> {
    let svg = match id {
        "customskinloader" | "customskinloader-bootstrap" | "customskinloader_fabric" => {
            CUSTOMSKINLOADER_ICON
        }
        _ => return None,
    };
    Some(format!(
        "data:image/svg+xml;base64,{}",
        base64_encode(svg.as_bytes())
    ))
}
const CUSTOMSKINLOADER_ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\" viewBox=\"0 0 64 64\"><defs><linearGradient id=\"bg\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#35415b\"/><stop offset=\"1\" stop-color=\"#141922\"/></linearGradient><linearGradient id=\"gl\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"#9ede5a\"/><stop offset=\"1\" stop-color=\"#5d9a2c\"/></linearGradient></defs><rect width=\"64\" height=\"64\" rx=\"15\" fill=\"url(#bg)\"/><rect x=\"0.5\" y=\"0.5\" width=\"63\" height=\"63\" rx=\"14.5\" fill=\"none\" stroke=\"#ffffff\" stroke-opacity=\"0.08\"/><rect x=\"11\" y=\"14\" width=\"25\" height=\"25\" rx=\"3\" fill=\"#c39468\"/><rect x=\"11\" y=\"14\" width=\"25\" height=\"8\" rx=\"3\" fill=\"#3b2a1a\"/><rect x=\"16\" y=\"25\" width=\"5\" height=\"5\" fill=\"#ffffff\"/><rect x=\"17\" y=\"26\" width=\"3\" height=\"3\" fill=\"#2f3b8f\"/><rect x=\"27\" y=\"25\" width=\"5\" height=\"5\" fill=\"#ffffff\"/><rect x=\"28\" y=\"26\" width=\"3\" height=\"3\" fill=\"#2f3b8f\"/><rect x=\"22\" y=\"33\" width=\"5\" height=\"2\" fill=\"#8a6244\"/><g transform=\"translate(45 38)\" fill=\"none\" stroke=\"url(#gl)\" stroke-width=\"2.6\"><circle r=\"11\"/><ellipse rx=\"4.5\" ry=\"11\" stroke-width=\"2\"/><path d=\"M-11 0h22\" stroke-width=\"2\"/></g></svg>";
fn base64_encode(data: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(data)
}
/// Async backfill metadata - batch reads/writes installed_meta.json once and
/// never blocks a Tauri sync IPC thread with block_on().
pub async fn backfill_meta(ptype: &str) -> std::collections::BTreeMap<String, store::InstalledMeta> {
    let ptype = canonical_ptype(ptype);
    let files = list(ptype);
    let prefix = format!("{ptype}/");
    let snapshot = store::load_meta();
    let mut updates: Vec<(String, store::InstalledMeta)> = Vec::new();

    let mut pending: Vec<(String, String, store::InstalledMeta)> = Vec::new();
    for f in &files {
        let key = store::meta_key(ptype, f);
        let prev_cached = snapshot.get(&key).cloned();
        let stale = match prev_cached.clone() {
            None => true,
            Some(mut cached) => {
                let before_norm = (
                    cached.mod_id.clone(),
                    cached.title.clone(),
                    cached.icon_url.clone(),
                );
                normalize_meta(&mut cached);
                if before_norm
                    != (
                        cached.mod_id.clone(),
                        cached.title.clone(),
                        cached.icon_url.clone(),
                    )
                {
                    updates.push((key.clone(), cached.clone()));
                }
                (cached.version.is_empty() && ptype == "mod")
                    || cached.version.contains("${")
                    || (cached.mc_version.is_empty() && ptype != "shaderpack")
            }
        };
        if stale {
            let ptype_owned = ptype.to_string();
            let f_owned = f.clone();
            let mut m = tokio::task::spawn_blocking(move || extract_meta(&ptype_owned, &f_owned))
                .await
                .unwrap_or_default();
            if let Some(old) = prev_cached {
                if m.title.is_empty() && !old.title.is_empty() {
                    m.title = old.title;
                }
                if m.icon_url.is_empty() && !old.icon_url.is_empty() {
                    m.icon_url = old.icon_url;
                }
                if m.description.is_empty() && !old.description.is_empty() {
                    m.description = old.description;
                }
                if m.mod_id.is_empty() && !old.mod_id.is_empty() {
                    m.mod_id = old.mod_id;
                }
            }
            pending.push((key, f.clone(), m));
        }
    }

    let need_lookup: Vec<String> = pending
        .iter()
        .filter(|(_, _, m)| m.icon_url.is_empty() || m.title.is_empty())
        .map(|(_, f, _)| f.clone())
        .collect();
    let batch_found = if !need_lookup.is_empty() {
        modrinth_meta_batch(ptype, &need_lookup).await
    } else {
        std::collections::HashMap::new()
    };

    for (key, f, mut m) in pending {
        if m.icon_url.is_empty() || m.title.is_empty() {
            if let Some(fresh) = batch_found.get(&f) {
                if m.title.is_empty() {
                    m.title = fresh.title.clone();
                }
                if m.icon_url.is_empty() {
                    m.icon_url = fresh.icon_url.clone();
                }
                if m.description.is_empty() {
                    m.description = fresh.description.clone();
                }
                if m.mod_id.is_empty() {
                    m.mod_id = fresh.mod_id.clone();
                }
                if m.version.is_empty() && !fresh.version.is_empty() {
                    m.version = fresh.version.clone();
                }
                if m.mc_version.is_empty() && !fresh.mc_version.is_empty() {
                    m.mc_version = fresh.mc_version.clone();
                }
            }
        }
        if m.mc_version.is_empty() {
            let fn_mc = mc_version_from_filename(&f);
            if !fn_mc.is_empty() {
                m.mc_version = fn_mc;
            } else {
                m.mc_version = "-".into();
            }
        }
        if !m.title.is_empty()
            || !m.icon_url.is_empty()
            || !m.version.is_empty()
            || !m.mc_version.is_empty()
        {
            updates.push((key, m));
        }
    }

    store::update_meta(|map| {
        map.retain(|k, _| {
            if !k.starts_with(&prefix) {
                return true;
            }
            let fname = &k[prefix.len()..];
            files.iter().any(|f| f == fname)
        });
        for (k, m) in updates {
            map.insert(k, m);
        }
        let mut out = std::collections::BTreeMap::new();
        for f in &files {
            if let Some(m) = map.get(&store::meta_key(ptype, f)) {
                out.insert(f.clone(), m.clone());
            }
        }
        out
    })
}

/// Normalize id/name for duplicate grouping: Unicode alphanumeric lowercase.
fn norm_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
}

/// Explicit duplicate cleanup: keeps the enabled (and newest) copy of each mod
/// WITHIN the same (mod_id, loader, MC family) so mods for different Minecraft
/// versions (e.g. Sodium 1.21.4 + Sodium 1.20.1) are never falsely deleted.
pub fn dedupe_versions(ptype: &str) -> usize {
    use std::collections::BTreeMap;
    let ptype = canonical_ptype(ptype);
    if ptype != "mod" {
        return 0;
    }
    let meta_map = store::load_meta();
    let mut groups: BTreeMap<String, Vec<(String, u128, bool)>> = BTreeMap::new();
    for f in list(ptype) {
        let m = meta_map
            .get(&store::meta_key(ptype, &f))
            .cloned()
            .unwrap_or_else(|| extract_meta(ptype, &f));
        let id_key = norm_key(&m.mod_id);
        if id_key.is_empty() {
            continue;
        }
        let fam = mc_family(&m.mc_version)
            .or_else(|| mc_family(&mc_version_from_filename(&f)))
            .map(|(maj, min)| format!("{maj}.{min}"))
            .unwrap_or_default();
        let key = format!("{id_key}:{}:{fam}", m.loader.to_ascii_lowercase());
        let path = dir_for(ptype).join(&f);
        let t = std::fs::metadata(&path)
            .ok()
            .and_then(|x| x.modified().ok())
            .and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        groups
            .entry(key)
            .or_default()
            .push((f.clone(), t, !is_disabled(&f)));
    }
    let mut removed = 0usize;
    for (_, mut v) in groups {
        if v.len() < 2 {
            continue;
        }
        v.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
        for (f, _, _) in v.into_iter().skip(1) {
            if delete(ptype, &f).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Batch lookup Modrinth metadata for multiple files in 2 HTTP requests total
/// (`POST /v2/version_files` + `GET /v2/projects?ids=[...]`), instead of 2*N sequential calls.
async fn modrinth_meta_batch(
    ptype: &str,
    filenames: &[String],
) -> std::collections::HashMap<String, store::InstalledMeta> {
    use crate::mojang;
    use std::collections::{BTreeSet, HashMap};
    let mut out = HashMap::new();
    if filenames.is_empty() {
        return out;
    }
    let dir = crate::store::content_dir_for(ptype);
    let files_owned: Vec<String> = filenames.to_vec();
    let hash_pairs: Vec<(String, String)> = tokio::task::spawn_blocking(move || {
        files_owned
            .into_iter()
            .filter_map(|f| {
                let h = mojang::sha1_of(&dir.join(&f))?;
                Some((f, h))
            })
            .collect()
    })
    .await
    .unwrap_or_default();

    if hash_pairs.is_empty() {
        return out;
    }

    for chunk in hash_pairs.chunks(100) {
        let hashes: Vec<&str> = chunk.iter().map(|(_, h)| h.as_str()).collect();
        let body = serde_json::json!({
            "hashes": hashes,
            "algorithm": "sha1"
        });
        let Ok(ver_map) = mojang::post_json_retry::<_, HashMap<String, serde_json::Value>>(
            "https://api.modrinth.com/v2/version_files",
            &body,
            "Modrinth batch lookup failed",
        )
        .await
        else {
            continue;
        };

        let mut pids: BTreeSet<String> = BTreeSet::new();
        for v in ver_map.values() {
            if let Some(pid) = v.get("project_id").and_then(|x| x.as_str()) {
                if !pid.is_empty()
                    && pid.len() <= 64
                    && pid
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                {
                    pids.insert(pid.to_string());
                }
            }
        }
        if pids.is_empty() {
            continue;
        }
        let ids_vec: Vec<&str> = pids.iter().map(String::as_str).collect();
        let Ok(ids_json) = serde_json::to_string(&ids_vec) else {
            continue;
        };
        let mut encoded = String::with_capacity(ids_json.len() * 2);
        for b in ids_json.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                encoded.push(b as char);
            } else {
                encoded.push_str(&format!("%{b:02X}"));
            }
        }
        let proj_url = format!("https://api.modrinth.com/v2/projects?ids={encoded}");
        let Ok(projs) = mojang::fetch_json_retry::<Vec<serde_json::Value>>(
            &proj_url,
            "Modrinth batch projects failed",
        )
        .await
        else {
            continue;
        };
        let mut proj_by_id: HashMap<String, serde_json::Value> = HashMap::new();
        for p in projs {
            if let Some(id) = p.get("id").and_then(|x| x.as_str()) {
                proj_by_id.insert(id.to_string(), p);
            }
        }

        for (fname, sha1) in chunk {
            let Some(v) = ver_map.get(sha1) else {
                continue;
            };
            let Some(pid) = v.get("project_id").and_then(|x| x.as_str()) else {
                continue;
            };
            let Some(p) = proj_by_id.get(pid) else {
                continue;
            };
            let version_num = v
                .get("version_number")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let fn_mc = mc_version_from_filename(fname);
            let game_vers = v
                .get("game_versions")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    let list: Vec<&str> = arr.iter().filter_map(|g| g.as_str()).collect();
                    clean_mc_version_spec(&list.join(" "), &fn_mc)
                })
                .unwrap_or(fn_mc);
            out.insert(
                fname.clone(),
                store::InstalledMeta {
                    title: p
                        .get("title")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    icon_url: p
                        .get("icon_url")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    version: version_num,
                    mc_version: game_vers,
                    description: p
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    mod_id: p
                        .get("slug")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    ..Default::default()
                },
            );
        }
    }
    out
}

/// Re-read every jar and refresh the metadata cache while preserving Modrinth icons/titles
/// when the jar itself does not embed one. Never silently deletes files.
pub async fn rescan_meta(ptype: &str) -> usize {
    let ptype = canonical_ptype(ptype);
    let files = list(ptype);
    let prefix = format!("{ptype}/");
    let snapshot = store::load_meta();
    let mut pending: Vec<(String, String, store::InstalledMeta)> = Vec::new();
    for f in &files {
        let key = store::meta_key(ptype, f);
        let prev = snapshot.get(&key).cloned();
        let ptype_owned = ptype.to_string();
        let f_owned = f.clone();
        let mut m = tokio::task::spawn_blocking(move || extract_meta(&ptype_owned, &f_owned))
            .await
            .unwrap_or_default();
        if let Some(old) = prev {
            if m.icon_url.is_empty() && !old.icon_url.is_empty() {
                m.icon_url = old.icon_url;
            }
            if m.title.is_empty() && !old.title.is_empty() {
                m.title = old.title;
            }
            if m.description.is_empty() && !old.description.is_empty() {
                m.description = old.description;
            }
        }
        pending.push((key, f.clone(), m));
    }

    let need_lookup: Vec<String> = pending
        .iter()
        .filter(|(_, _, m)| m.icon_url.is_empty() || m.title.is_empty())
        .map(|(_, f, _)| f.clone())
        .collect();
    let batch_found = if !need_lookup.is_empty() {
        modrinth_meta_batch(ptype, &need_lookup).await
    } else {
        std::collections::HashMap::new()
    };

    let mut refreshed: Vec<(String, store::InstalledMeta)> = Vec::with_capacity(pending.len());
    for (key, f, mut m) in pending {
        if m.icon_url.is_empty() || m.title.is_empty() {
            if let Some(fresh) = batch_found.get(&f) {
                if m.title.is_empty() {
                    m.title = fresh.title.clone();
                }
                if m.icon_url.is_empty() {
                    m.icon_url = fresh.icon_url.clone();
                }
                if m.description.is_empty() {
                    m.description = fresh.description.clone();
                }
                if m.mod_id.is_empty() {
                    m.mod_id = fresh.mod_id.clone();
                }
                if m.version.is_empty() && !fresh.version.is_empty() {
                    m.version = fresh.version.clone();
                }
                if m.mc_version.is_empty() && !fresh.mc_version.is_empty() {
                    m.mc_version = fresh.mc_version.clone();
                }
            }
        }
        normalize_meta(&mut m);
        refreshed.push((key, m));
    }
    let count = refreshed.len();
    store::update_meta(|map| {
        map.retain(|k, _| {
            if !k.starts_with(&prefix) {
                return true;
            }
            let fname = &k[prefix.len()..];
            files.iter().any(|f| f == fname)
        });
        for (k, m) in refreshed {
            map.insert(k, m);
        }
    });
    count
}

/// Which declared dependencies of ENABLED mods are missing from the enabled mods folder.
pub fn missing_depends(ptype: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let ptype = canonical_ptype(ptype);
    let files = list(ptype);
    let map = store::load_meta();
    let mut present: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for f in &files {
        if is_disabled(f) {
            continue;
        }
        if let Some(m) = map.get(&store::meta_key(ptype, f)) {
            if !m.mod_id.is_empty() {
                present.insert(m.mod_id.to_ascii_lowercase());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    for f in &files {
        if is_disabled(f) {
            continue;
        }
        let Some(m) = map.get(&store::meta_key(ptype, f)) else {
            continue;
        };
        let missing: Vec<String> = m
            .depends
            .iter()
            .filter(|d| !present.contains(&d.to_ascii_lowercase()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            out.insert(f.clone(), missing);
        }
    }
    out
}
fn validate_name(filename: &str) -> Result<(), String> {
    crate::mojang::validate_single_segment(filename)
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct TrashEntry {
    pub id: String,
    pub ptype: String,
    pub name: String,
    pub meta: Option<store::InstalledMeta>,
}

fn trash_dir(ptype: &str) -> std::path::PathBuf {
    store::root().join("trash").join(canonical_ptype(ptype))
}

pub fn delete(ptype: &str, filename: &str) -> Result<TrashEntry, String> {
    let ptype = canonical_ptype(ptype);
    validate_name(filename)?;
    let src = dir_for(ptype).join(filename);
    let meta_info = std::fs::symlink_metadata(&src).map_err(|_| "File not found".to_string())?;
    if meta_info.is_dir() {
        return Err("Refusing to delete directory".into());
    }
    if meta_info.file_type().is_symlink() {
        std::fs::remove_file(&src).map_err(|e| e.to_string())?;
        let meta = store::get_installed_meta(ptype, filename);
        store::remove_installed_meta(ptype, filename);
        return Ok(TrashEntry {
            id: format!("sym-{}", store::next_seq()),
            ptype: ptype.to_string(),
            name: filename.to_string(),
            meta,
        });
    }
    let tdir = trash_dir(ptype);
    std::fs::create_dir_all(&tdir).map_err(|e| e.to_string())?;
    let id = format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        store::next_seq()
    );
    let stored = tdir.join(&id);
    if std::fs::rename(&src, &stored).is_err() {
        std::fs::copy(&src, &stored).map_err(|e| e.to_string())?;
        std::fs::remove_file(&src).map_err(|e| e.to_string())?;
    }
    let meta = store::get_installed_meta(ptype, filename);
    store::remove_installed_meta(ptype, filename);
    let entry = TrashEntry {
        id: id.clone(),
        ptype: ptype.to_string(),
        name: filename.to_string(),
        meta: meta.clone(),
    };
    let manifest = tdir.join(format!("{id}.json"));
    let _ = store::write_json(&manifest, &entry);
    Ok(entry)
}

pub fn restore_delete(ptype: &str, id: &str) -> Result<String, String> {
    let ptype = canonical_ptype(ptype);
    validate_name(id)?;
    let tdir = trash_dir(ptype);
    let manifest = tdir.join(format!("{id}.json"));
    let entry: TrashEntry = store::read_json(&manifest).ok_or("Nothing to undo")?;
    if canonical_ptype(&entry.ptype) != ptype {
        return Err("Nothing to undo".into());
    }
    validate_name(&entry.name)?;
    let stored = tdir.join(id);
    let dest = dir_for(ptype).join(&entry.name);
    if dest.exists() {
        return Err(format!("A file named \"{}\" already exists", entry.name));
    }
    if std::fs::rename(&stored, &dest).is_err() {
        std::fs::copy(&stored, &dest).map_err(|e| e.to_string())?;
        std::fs::remove_file(&stored).map_err(|e| e.to_string())?;
    }
    if let Some(m) = &entry.meta {
        store::record_installed_meta(ptype, &entry.name, m);
    }
    let _ = std::fs::remove_file(&manifest);
    Ok(entry.name)
}

/// Remove old trash entries (>14 days or beyond 30 per content type) on startup.
pub fn prune_trash() {
    let max_age = std::time::Duration::from_secs(14 * 24 * 3600);
    let now = std::time::SystemTime::now();
    for ptype in ["mod", "resourcepack", "shaderpack"] {
        let tdir = trash_dir(ptype);
        let Ok(rd) = std::fs::read_dir(&tdir) else {
            continue;
        };
        let mut manifests: Vec<(std::path::PathBuf, std::time::SystemTime)> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("json") {
                let mtime = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                manifests.push((p, mtime));
            }
        }
        manifests.sort_by_key(|b| std::cmp::Reverse(b.1));
        for (idx, (manifest_path, mtime)) in manifests.into_iter().enumerate() {
            let expired = now
                .duration_since(mtime)
                .map(|d| d > max_age)
                .unwrap_or(false);
            if idx >= 30 || expired {
                if let Some(stem) = manifest_path.file_stem() {
                    let _ = std::fs::remove_file(tdir.join(stem));
                }
                let _ = std::fs::remove_file(&manifest_path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mc_version_across_modern_and_legacy_filenames() {
        assert_eq!(mc_version_from_filename("sodium-fabric-0.5.11+mc1.20.1.jar"), "1.20.1");
        assert_eq!(mc_version_from_filename("iris-1.7.2+mc1.20.1.jar"), "1.20.1");
        assert_eq!(mc_version_from_filename("OptiFine_1.8.9_HD_U_M5.jar"), "1.8.9");
        assert_eq!(mc_version_from_filename("OptiFine_1.12.2_HD_U_G5.jar"), "1.12.2");
        assert_eq!(mc_version_from_filename("Thaumcraft-1.7.10-4.2.3.5.jar"), "1.7.10");
        assert_eq!(mc_version_from_filename("jei-1.16.5-7.8.0.1009.jar.disabled"), "1.16.5");
        assert_eq!(mc_version_from_filename("SkyblockAddons-1.7.1-for-MC-1.8.9.jar"), "1.8.9");
        assert_eq!(mc_version_from_filename("modmenu-11.0.3.jar"), "");
        assert_eq!(mc_version_from_filename("somemod-1.2.3.jar"), "");
    }

    #[test]
    fn cleans_manifest_mc_ranges_accurately() {
        assert_eq!(clean_mc_version_spec("[1.16.5,1.17)", ""), "1.16.5");
        assert_eq!(clean_mc_version_spec("[1.20.1,1.21)", ""), "1.20.1");
        assert_eq!(clean_mc_version_spec(">=1.20.1 <1.21", ""), "1.20.1");
        assert_eq!(clean_mc_version_spec(">=1.20.1 <=1.20.4", ""), "1.20.1-1.20.4");
        assert_eq!(clean_mc_version_spec("~1.20", "1.20.1"), "1.20.1");
        assert_eq!(clean_mc_version_spec("~1.20", ""), "1.20.x");
        assert_eq!(clean_mc_version_spec("1.12.2", ""), "1.12.2");
    }

    #[test]
    fn parses_forge_mods_toml_minecraft_range_and_optional_deps() {
        let toml = r#"
modLoader="javafml"
loaderVersion="[36,)"
[[mods]]
modId="jei"
version="${file.jarVersion}"
displayName="Just Enough Items"
authors="mezz"
description="Item recipe viewer"

[[dependencies.jei]]
    modId="forge"
    mandatory=true
    versionRange="[36.2.0,)"

[[dependencies.jei]]
    versionRange="[1.16.5,1.17)"
    modId="minecraft"
    mandatory=true

[[dependencies.jei]]
    modId="curios"
    mandatory=false
    versionRange="[1.16.5-4.0,)"
"#;
        let parsed = parse_mods_toml(toml).expect("valid mods.toml");
        assert_eq!(parsed.mod_id, "jei");
        assert_eq!(clean_mc_version_spec(&parsed.mc_range, ""), "1.16.5");
        assert!(parsed.depends.is_empty(), "optional deps must not trigger missing warning");
    }
}
