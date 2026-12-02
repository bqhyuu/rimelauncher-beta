use crate::{mods, mojang, store};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static SEARCH_CACHE: Mutex<Option<HashMap<String, (Instant, serde_json::Value)>>> =
    Mutex::new(None);

fn map_project_type(ptype: &str) -> &'static str {
    match ptype {
        "resourcepack" => "resourcepack",
        "shaderpack" | "shader" => "shader",
        _ => "mod",
    }
}

fn validate_project_id(id: &str) -> Result<&str, String> {
    let t = id.trim();
    if t.is_empty()
        || t.len() > 64
        || !t
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Invalid project identifier".into());
    }
    Ok(t)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn search_catalog(
    ptype: String,
    query: String,
    mc_version: Option<String>,
    loader: Option<String>,
    category: Option<String>,
    sort: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<serde_json::Value, String> {
    let mtype = map_project_type(&ptype);
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{mtype}")]];
    if let Some(mc) = mc_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        mojang::validate_single_segment(mc)?;
        facets.push(vec![format!("versions:{mc}")]);
    }
    if mtype == "mod" {
        if let Some(ld) = loader
            .as_deref()
            .map(str::trim)
            .filter(|s| matches!(*s, "fabric" | "quilt" | "forge" | "neoforge"))
        {
            facets.push(vec![format!("categories:{ld}")]);
        }
    }
    if let Some(cat) = category.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if cat
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            facets.push(vec![format!("categories:{cat}")]);
        }
    }

    let index = match sort.as_deref() {
        Some("downloads") => "downloads",
        Some("follows") => "follows",
        Some("newest") => "newest",
        Some("updated") => "updated",
        _ => "relevance",
    };
    let lim = limit.unwrap_or(20).clamp(1, 40);
    let off = offset.unwrap_or(0).min(1000);
    let facets_json = serde_json::to_string(&facets).map_err(|e| e.to_string())?;
    let url = format!(
        "https://api.modrinth.com/v2/search?query={}&facets={}&index={index}&limit={lim}&offset={off}",
        url_encode(query.trim()),
        url_encode(&facets_json)
    );

    if let Ok(mut guard) = SEARCH_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        if let Some((at, val)) = map.get(&url) {
            if at.elapsed() < Duration::from_secs(90) {
                return Ok(val.clone());
            }
        }
    }

    let raw: serde_json::Value =
        mojang::fetch_json_retry(&url, "Failed to search Modrinth catalog").await?;

    let hits: Vec<serde_json::Value> = raw
        .get("hits")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|h| {
                    serde_json::json!({
                        "project_id": h.get("project_id").and_then(|x| x.as_str()).unwrap_or(""),
                        "slug": h.get("slug").and_then(|x| x.as_str()).unwrap_or(""),
                        "title": h.get("title").and_then(|x| x.as_str()).unwrap_or(""),
                        "author": h.get("author").and_then(|x| x.as_str()).unwrap_or(""),
                        "description": h.get("description").and_then(|x| x.as_str()).unwrap_or(""),
                        "icon_url": h.get("icon_url").and_then(|x| x.as_str()).unwrap_or(""),
                        "downloads": h.get("downloads").and_then(|x| x.as_u64()).unwrap_or(0),
                        "follows": h.get("follows").and_then(|x| x.as_u64()).unwrap_or(0),
                        "categories": h.get("categories").cloned().unwrap_or_else(|| serde_json::json!([])),
                        "versions": h.get("versions").cloned().unwrap_or_else(|| serde_json::json!([])),
                        "date_modified": h.get("date_modified").and_then(|x| x.as_str()).unwrap_or(""),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let res = serde_json::json!({
        "hits": hits,
        "total_hits": raw.get("total_hits").and_then(|x| x.as_u64()).unwrap_or(0),
        "offset": off,
        "limit": lim,
    });

    if let Ok(mut guard) = SEARCH_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(url, (Instant::now(), res.clone()));
    }

    Ok(res)
}

async fn fetch_project_versions(
    project_id: &str,
    mtype: &str,
    mc_version: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut qs: Vec<String> = Vec::new();
    if mtype == "mod" {
        if let Some(ld) = loader.filter(|s| matches!(*s, "fabric" | "quilt" | "forge" | "neoforge")) {
            let enc = serde_json::to_string(&vec![ld]).map_err(|e| e.to_string())?;
            qs.push(format!("loaders={}", url_encode(&enc)));
        }
    }
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        mojang::validate_single_segment(mc)?;
        let enc = serde_json::to_string(&vec![mc]).map_err(|e| e.to_string())?;
        qs.push(format!("game_versions={}", url_encode(&enc)));
    }
    let query_str = if qs.is_empty() {
        String::new()
    } else {
        format!("?{}", qs.join("&"))
    };
    let url = format!("https://api.modrinth.com/v2/project/{project_id}/version{query_str}");
    let mut list: Vec<serde_json::Value> =
        mojang::fetch_json_retry(&url, "Failed to load project versions").await?;

    // For resourcepacks/shaders, fall back to any compatible version if exact MC filter is empty.
    if list.is_empty() && mtype != "mod" && mc_version.is_some() {
        let fallback_url = format!("https://api.modrinth.com/v2/project/{project_id}/version");
        if let Ok(all) =
            mojang::fetch_json_retry::<Vec<serde_json::Value>>(&fallback_url, "Fallback versions").await
        {
            list = all;
        }
    }
    Ok(list)
}

#[tauri::command]
pub async fn get_catalog_project(
    project_id: String,
    ptype: String,
    mc_version: Option<String>,
    loader: Option<String>,
) -> Result<serde_json::Value, String> {
    let pid = validate_project_id(&project_id)?;
    let mtype = map_project_type(&ptype);
    let purl = format!("https://api.modrinth.com/v2/project/{pid}");
    let (proj_res, vers_res) = tokio::join!(
        mojang::fetch_json_retry::<serde_json::Value>(&purl, "Failed to load project details"),
        fetch_project_versions(pid, mtype, mc_version.as_deref(), loader.as_deref()),
    );
    let proj = proj_res?;
    let vers = vers_res.unwrap_or_default();

    let clean_vers: Vec<serde_json::Value> = vers
        .into_iter()
        .take(30)
        .filter_map(|v| {
            let files = v.get("files")?.as_array()?;
            let primary = files
                .iter()
                .find(|f| f.get("primary").and_then(|p| p.as_bool()) == Some(true))
                .or_else(|| files.first())?;
            let fname = primary.get("filename")?.as_str()?;
            Some(serde_json::json!({
                "id": v.get("id").and_then(|x| x.as_str()).unwrap_or(""),
                "name": v.get("name").and_then(|x| x.as_str()).unwrap_or(""),
                "version_number": v.get("version_number").and_then(|x| x.as_str()).unwrap_or(""),
                "version_type": v.get("version_type").and_then(|x| x.as_str()).unwrap_or("release"),
                "game_versions": v.get("game_versions").cloned().unwrap_or_else(|| serde_json::json!([])),
                "loaders": v.get("loaders").cloned().unwrap_or_else(|| serde_json::json!([])),
                "date_published": v.get("date_published").and_then(|x| x.as_str()).unwrap_or(""),
                "filename": fname,
                "size": primary.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
            }))
        })
        .collect();

    Ok(serde_json::json!({
        "id": proj.get("id").and_then(|x| x.as_str()).unwrap_or(pid),
        "slug": proj.get("slug").and_then(|x| x.as_str()).unwrap_or(""),
        "title": proj.get("title").and_then(|x| x.as_str()).unwrap_or(""),
        "description": proj.get("description").and_then(|x| x.as_str()).unwrap_or(""),
        "body": proj.get("body").and_then(|x| x.as_str()).unwrap_or(""),
        "icon_url": proj.get("icon_url").and_then(|x| x.as_str()).unwrap_or(""),
        "downloads": proj.get("downloads").and_then(|x| x.as_u64()).unwrap_or(0),
        "followers": proj.get("followers").and_then(|x| x.as_u64()).unwrap_or(0),
        "categories": proj.get("categories").cloned().unwrap_or_else(|| serde_json::json!([])),
        "source_url": proj.get("source_url").and_then(|x| x.as_str()).unwrap_or(""),
        "versions": clean_vers,
    }))
}

fn pick_best_version(
    versions: &[serde_json::Value],
    wanted_vid: Option<&str>,
) -> Option<serde_json::Value> {
    if let Some(vid) = wanted_vid.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(exact) = versions
            .iter()
            .find(|v| v.get("id").and_then(|x| x.as_str()) == Some(vid))
        {
            return Some(exact.clone());
        }
    }
    versions
        .iter()
        .find(|v| v.get("version_type").and_then(|x| x.as_str()) == Some("release"))
        .or_else(|| versions.first())
        .cloned()
}

fn is_allowed_modrinth_cdn(url: &str) -> bool {
    let trimmed = url.trim();
    mojang::validate_https_url(trimmed).is_ok()
        && (trimmed.starts_with("https://cdn.modrinth.com/")
            || trimmed.starts_with("https://cdn-raw.modrinth.com/"))
}

fn select_primary_file(
    version: &serde_json::Value,
    ptype: &str,
) -> Result<(String, String, Option<String>, Option<String>), String> {
    let files = version
        .get("files")
        .and_then(|f| f.as_array())
        .ok_or("No downloadable files in this release")?;
    let primary = files
        .iter()
        .find(|f| f.get("primary").and_then(|p| p.as_bool()) == Some(true))
        .or_else(|| files.first())
        .ok_or("No downloadable file found")?;
    let fname = primary
        .get("filename")
        .and_then(|x| x.as_str())
        .ok_or("Missing filename")?;
    mojang::validate_single_segment(fname)?;
    let lower = fname.to_ascii_lowercase();
    let allowed = if ptype == "mod" {
        lower.ends_with(".jar") || lower.ends_with(".zip")
    } else {
        lower.ends_with(".zip")
    };
    if !allowed {
        return Err(format!("Unsupported file format: {fname}"));
    }
    let url = primary
        .get("url")
        .and_then(|x| x.as_str())
        .ok_or("Missing download URL")?;
    if !is_allowed_modrinth_cdn(url) {
        return Err("Refusing untrusted Modrinth download host".into());
    }
    let sha1 = primary
        .pointer("/hashes/sha1")
        .and_then(|x| x.as_str())
        .filter(|s| mojang::validate_hex_hash(s, 40).is_ok())
        .map(|s| s.to_ascii_lowercase());
    let sha512 = primary
        .pointer("/hashes/sha512")
        .and_then(|x| x.as_str())
        .filter(|s| mojang::validate_hex_hash(s, 128).is_ok())
        .map(|s| s.to_ascii_lowercase());
    if sha1.is_none() && sha512.is_none() {
        return Err("Missing file checksum from Modrinth metadata".into());
    }
    Ok((fname.to_string(), url.to_string(), sha1, sha512))
}

#[derive(Serialize)]
pub struct CatalogInstallResult {
    pub filename: String,
    pub title: String,
    pub installed_deps: Vec<String>,
}

async fn download_single_project<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    canon_ptype: &str,
    mtype: &str,
    pid: &str,
    version_id: Option<&str>,
    mc_version: Option<&str>,
    loader: Option<&str>,
) -> Result<(String, String, Vec<String>), String> {
    let purl = format!("https://api.modrinth.com/v2/project/{pid}");
    let (proj, vers) = tokio::join!(
        mojang::fetch_json_retry::<serde_json::Value>(&purl, "Failed to load project info"),
        fetch_project_versions(pid, mtype, mc_version, loader),
    );
    let proj = proj?;
    let vers = vers?;
    let chosen = pick_best_version(&vers, version_id)
        .ok_or_else(|| "No compatible version available for the selected Minecraft version/loader".to_string())?;
    let (fname, url, sha1, sha512) = select_primary_file(&chosen, canon_ptype)?;
    let dest = mods::dir_for(canon_ptype).join(&fname);
    let title = proj
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or(&fname)
        .to_string();

    mojang::download_file(app, &url, &dest, "loader", &title, sha1.as_deref()).await?;
    if let Some(exp_512) = sha512.as_deref() {
        let dest_for_hash = dest.clone();
        let actual = tokio::task::spawn_blocking(move || mojang::sha512_of(&dest_for_hash))
            .await
            .ok()
            .flatten();
        if !actual
            .as_deref()
            .map(|h| h.eq_ignore_ascii_case(exp_512))
            .unwrap_or(false)
        {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("SHA-512 verification failed for {title}"));
        }
    }

    let ver_num = chosen
        .get("version_number")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let gv_list: Vec<&str> = chosen
        .get("game_versions")
        .and_then(|a| a.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let fn_mc = mods::mc_version_from_filename(&fname);
    let mc_ver = mods::clean_mc_version_spec(&gv_list.join(" "), &fn_mc);
    let slug = proj
        .get("slug")
        .and_then(|x| x.as_str())
        .unwrap_or(pid)
        .to_string();
    let loader_val = match canon_ptype {
        "resourcepack" => "pack".to_string(),
        "shaderpack" => "shader".to_string(),
        _ => chosen
            .get("loaders")
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
            .or(loader)
            .unwrap_or("")
            .to_string(),
    };
    let req_deps: Vec<String> = chosen
        .get("dependencies")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|d| d.get("dependency_type").and_then(|x| x.as_str()) == Some("required"))
                .filter_map(|d| d.get("project_id").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    store::record_installed_meta(
        canon_ptype,
        &fname,
        &store::InstalledMeta {
            title: title.clone(),
            icon_url: proj
                .get("icon_url")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            version: ver_num,
            mc_version: mc_ver,
            authors: Vec::new(),
            description: proj
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            mod_id: slug,
            loader: loader_val,
            depends: Vec::new(),
        },
    );

    Ok((fname, title, req_deps))
}

#[tauri::command]
pub async fn install_catalog_item(
    app: tauri::AppHandle,
    ptype: String,
    project_id: String,
    version_id: Option<String>,
    mc_version: Option<String>,
    loader: Option<String>,
) -> Result<CatalogInstallResult, String> {
    let pid = validate_project_id(&project_id)?.to_string();
    let canon_ptype = mods::canonical_ptype(&ptype).to_string();
    let mtype = map_project_type(&ptype);

    let (fname, title, req_deps) = download_single_project(
        &app,
        &canon_ptype,
        mtype,
        &pid,
        version_id.as_deref(),
        mc_version.as_deref(),
        loader.as_deref(),
    )
    .await?;

    let mut installed_deps = Vec::new();
    if canon_ptype == "mod" && !req_deps.is_empty() {
        let existing_files = mods::list("mod");
        let meta_map = store::load_meta();
        let mut present_ids: BTreeSet<String> = BTreeSet::new();
        for f in &existing_files {
            if let Some(m) = meta_map.get(&store::meta_key("mod", f)) {
                if !m.mod_id.is_empty() {
                    present_ids.insert(m.mod_id.to_ascii_lowercase());
                }
            }
        }
        for dep_pid in req_deps.into_iter().take(4) {
            if validate_project_id(&dep_pid).is_err() {
                continue;
            }
            let dep_info_url = format!("https://api.modrinth.com/v2/project/{dep_pid}");
            if let Ok(dp) = mojang::fetch_json_retry::<serde_json::Value>(&dep_info_url, "Dep lookup").await {
                let slug = dp
                    .get("slug")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !slug.is_empty() && present_ids.contains(&slug) {
                    continue;
                }
            }
            if let Ok((_, dep_title, _)) = download_single_project(
                &app,
                "mod",
                "mod",
                &dep_pid,
                None,
                mc_version.as_deref(),
                loader.as_deref(),
            )
            .await
            {
                installed_deps.push(dep_title);
            }
        }
    }

    store::emit_progress(&app, "done", 1, 1, "Ready");
    Ok(CatalogInstallResult {
        filename: fname,
        title,
        installed_deps,
    })
}
