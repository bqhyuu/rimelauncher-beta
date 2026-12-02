use crate::java;
use crate::mojang::{self, VersionJson};
use crate::store;
use std::collections::BTreeSet;
use std::fs;
async fn install_meta_profile<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    meta_base: &str,
    mc: &str,
    loader: &str,
    want: Option<&str>,
) -> Result<String, String> {
    mojang::validate_single_segment(mc)?;
    mojang::validate_single_segment(loader)?;
    let list: Vec<serde_json::Value> = mojang::fetch_json_retry(
        &format!("{meta_base}/loader"),
        "Failed to load the loader version list",
    )
    .await?;
    let versions: Vec<String> = list
        .iter()
        .filter_map(|v| v.get("version").and_then(|v| v.as_str()))
        .map(str::to_string)
        .collect();
    let lv = match want {
        Some(w) => pick_exact(&versions, w).ok_or_else(|| not_available(loader, w, mc))?,
        // Quilt's list is unordered and starts with betas: take the newest release.
        None => versions
            .iter()
            .filter(|v| !is_prerelease(v))
            .max_by_key(|v| release_key(v))
            .or_else(|| versions.first())
            .cloned()
            .ok_or("Failed to get the loader version")?,
    };
    mojang::validate_single_segment(&lv)?;
    let vid = format!("{loader}-loader-{lv}-{mc}");
    mojang::validate_single_segment(&vid)?;
    let dir = store::root().join("versions").join(&vid);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let url = format!("{meta_base}/loader/{mc}/{lv}/profile/json");
    let mut vj: VersionJson =
        mojang::fetch_json_retry(&url, "Failed to load the loader profile").await?;
    vj.id = vid.clone();
    store::write_json(&dir.join(format!("{vid}.json")), &vj)?;
    let libs = mojang::merged_libraries(&[vj]);
    mojang::download_libraries(app, &libs).await?;
    Ok(vid)
}
pub async fn install_fabric<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mc: &str,
    want: Option<&str>,
) -> Result<String, String> {
    install_meta_profile(app, "https://meta.fabricmc.net/v2/versions", mc, "fabric", want).await
}
pub async fn install_quilt<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mc: &str,
    want: Option<&str>,
) -> Result<String, String> {
    install_meta_profile(app, "https://meta.quiltmc.org/v3/versions", mc, "quilt", want).await
}
/// Khoá so sánh số học: "47.10.0" > "47.9.0" (so chuỗi thì ngược lại).
fn numeric_key(s: &str) -> Vec<u64> {
    let mut key = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            key.push(cur.parse().unwrap_or(0));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        key.push(cur.parse().unwrap_or(0));
    }
    key
}
fn not_available(loader: &str, want: &str, mc: &str) -> String {
    let name = match loader {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        other => other,
    };
    format!("{name} {want} is not available for {mc}")
}

/// Pre-release builds say so in their name (0.20.0-beta.9, 21.1.0-beta, 1.0.0-rc.1).
fn is_prerelease(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    ["-beta", "-alpha", "-rc", "-pre", ".beta", ".alpha"].iter().any(|t| l.contains(t))
}

/// Newest-first order that puts a release above its own betas: 0.20.0 > 0.20.0-beta.9 > 0.19.5.
fn release_key(v: &str) -> (Vec<u64>, u8, Vec<u64>) {
    let cut = v.find(['-', '+']).unwrap_or(v.len());
    (numeric_key(&v[..cut]), u8::from(!is_prerelease(v)), numeric_key(&v[cut..]))
}

pub fn pick_exact(versions: &[String], want: &str) -> Option<String> {
    versions.iter().find(|v| v.as_str() == want).cloned()
}

/// Forge maven names builds `{mc}-{build}`, and some old ones add a `-{mc}` tail.
pub fn pick_forge(versions: &[String], mc: &str, want: &str) -> Option<String> {
    let exact = format!("{mc}-{want}");
    let tailed = format!("{exact}-");
    versions
        .iter()
        .find(|v| **v == exact || v.starts_with(&tailed))
        .cloned()
}

async fn forge_installer_urls(mc: &str, want: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let base = "https://maven.minecraftforge.net/net/minecraftforge/forge";
    let xml = mojang::fetch_text_retry(
        &format!("{base}/maven-metadata.xml"),
        "Failed to load the Forge version list",
    )
    .await?;
    let mut versions: Vec<String> = Vec::new();
    for chunk in xml.split("<version>").skip(1) {
        if let Some(end) = chunk.find("</version>") {
            let v = chunk[..end].trim();
            if v.starts_with(&format!("{mc}-")) {
                versions.push(v.to_string());
            }
        }
    }
    if let Some(w) = want {
        let v = pick_forge(&versions, mc, w).ok_or_else(|| not_available("forge", w, mc))?;
        versions = vec![v];
    }
    if versions.is_empty() {
        return Err(format!("Forge is not available for {mc}"));
    }
    let mut out: Vec<(String, String)> = versions
        .iter()
        .map(|v| {
            (
                format!("{base}/{v}/forge-{v}-installer.jar"),
                format!("forge-{v}-installer.jar"),
            )
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(numeric_key(&b.0)));
    Ok(out)
}
fn read_installer_target_vid(installer: &std::path::Path) -> Option<String> {
    use std::io::Read as _;
    let f = fs::File::open(installer).ok()?;
    let mut zip = zip::ZipArchive::new(f).ok()?;
    let entry = zip.by_name("install_profile.json").ok()?;
    let mut raw = String::new();
    entry.take(1024 * 1024).read_to_string(&mut raw).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let vid = val
        .get("version")
        .and_then(|v| v.as_str())
        .or_else(|| val.pointer("/install/target").and_then(|v| v.as_str()))?;
    mojang::validate_single_segment(vid).ok()?;
    Some(vid.to_string())
}

async fn run_installer<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    installer: &std::path::Path,
    before: &BTreeSet<String>,
    java_major: u32,
) -> Result<String, String> {
    let expected_vid = read_installer_target_vid(installer);
    let java = java::ensure_java(app, java_major).await?;
    let profiles = store::root().join("launcher_profiles.json");
    if !profiles.exists() {
        let _ = fs::write(&profiles, "{\"profiles\":{},\"settings\":{},\"version\":3}");
    }
    store::emit_progress(app, "loader", 0, 1, "Running Forge/NeoForge installer…");
    // Run the installer from the cache dir so its `<jar>.log` lands there instead of the
    // launcher's working directory, and cap it so a hung JVM can't block the install forever.
    let cache_dir = store::root().join("cache");
    let _ = fs::create_dir_all(&cache_dir);
    let mut installer_cmd = tokio::process::Command::new(&java);
    installer_cmd
        .arg("-jar")
        .arg(installer)
        .arg("--installClient")
        .arg(store::root())
        .current_dir(&cache_dir)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    /* Windows: không bật cửa sổ console đen cho java.exe */
    #[cfg(windows)]
    installer_cmd.creation_flags(0x0800_0000);
    let child = installer_cmd.spawn().map_err(|e| e.to_string())?;
    let out = match tokio::time::timeout(
        std::time::Duration::from_secs(600),
        child.wait_with_output(),
    )
    .await
    {
        Ok(r) => r.map_err(|e| e.to_string())?,
        Err(_) => return Err("Installer timed out after 10 minutes".into()),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        let out_s = String::from_utf8_lossy(&out.stdout).to_string();
        let log_dir = store::root().join("logs");
        let _ = fs::create_dir_all(&log_dir);
        let _ = fs::write(
            log_dir.join("installer.log"),
            format!(
                "=== {} ===\n--- stdout ---\n{}\n--- stderr ---\n{}",
                installer.display(),
                out_s,
                err
            ),
        );
        let mut lines: Vec<&str> = err
            .lines()
            .chain(out_s.lines())
            .filter(|l| !l.trim().is_empty())
            .collect();
        let msg = lines.pop().unwrap_or("").to_string();
        return Err(format!("Installer error: {msg}"));
    }
    if let Some(vid) = expected_vid {
        if store::root()
            .join("versions")
            .join(&vid)
            .join(format!("{vid}.json"))
            .exists()
        {
            return Ok(vid);
        }
    }
    let after = mojang::installed_versions();
    let new: Vec<String> = after
        .iter()
        .filter(|v| !before.contains(*v))
        .cloned()
        .collect();
    new.first()
        .cloned()
        .ok_or_else(|| "Installer did not create a new version".into())
}
async fn fetch_maven_sha1(jar_url: &str) -> Result<String, String> {
    let text = mojang::fetch_text_retry(
        &format!("{jar_url}.sha1"),
        "Failed to fetch installer SHA-1 checksum",
    )
    .await?;
    let hash = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    mojang::validate_hex_hash(&hash, 40)?;
    Ok(hash)
}

pub async fn install_forge<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mc: &str,
    want: Option<&str>,
) -> Result<String, String> {
    let (c, p) = mojang::resolve_chain(mc).await?;
    let java_major = java::required_major(&c, &p);
    let before = mojang::installed_versions();
    let cache = store::root().join("cache");
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let mut last_err = String::new();
    for (url, fname) in forge_installer_urls(mc, want).await? {
        mojang::validate_single_segment(&fname)?;
        let dest = cache.join(&fname);
        let sha1 = match fetch_maven_sha1(&url).await {
            Ok(h) => h,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        match mojang::download_file(app, &url, &dest, "loader", &fname, Some(&sha1)).await {
            Ok(()) => match run_installer(app, &dest, &before, java_major).await {
                Ok(vid) => return Ok(vid),
                Err(e) => last_err = e,
            },
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}
/// NeoForge 1.20.1 builds (e.g. "1.20.1-47.1.7") from the legacy net/neoforged/forge repo.
/// Empty for any other version. Network errors are swallowed so the main list still shows.
async fn neoforge_legacy_builds(mc: &str) -> Vec<String> {
    if mc != "1.20.1" {
        return Vec::new();
    }
    let xml = match mojang::fetch_text_retry(
        "https://maven.neoforged.net/releases/net/neoforged/forge/maven-metadata.xml",
        "NeoForge 1.20.1 list",
    )
    .await
    {
        Ok(x) => x,
        Err(_) => return Vec::new(),
    };
    let prefix = format!("{mc}-");
    xml.split("<version>")
        .skip(1)
        .filter_map(|c| c.find("</version>").map(|e| c[..e].trim().to_string()))
        .filter(|v| v.starts_with(&prefix))
        .collect()
}

pub async fn install_neoforge<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mc: &str,
    want: Option<&str>,
) -> Result<String, String> {
    let (c, p) = mojang::resolve_chain(mc).await?;
    let java_major = java::required_major(&c, &p);
    let parsed: serde_json::Value = mojang::fetch_json_retry(
        "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
        "Failed to load the NeoForge version list",
    )
    .await?;
    let versions = parsed
        .get("versions")
        .and_then(|v| v.as_array())
        .ok_or("Failed to read the NeoForge version list")?;
    let mut matching = neoforge_for(versions, mc);
    matching.extend(neoforge_legacy_builds(mc).await);
    let v = match want {
        Some(w) => pick_exact(&matching, w).ok_or_else(|| not_available("neoforge", w, mc))?,
        None => matching
            .iter()
            .max_by_key(|s| numeric_key(s))
            .cloned()
            .ok_or_else(|| format!("NeoForge is not available for {mc}"))?,
    };
    mojang::validate_single_segment(&v)?;
    let before = mojang::installed_versions();
    let cache = store::root().join("cache");
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    // 1.20.1 ("1.20.1-47.x") sits in the forge repo as a `forge-` artifact; newer ones ("21.x")
    // are `neoforge-` artifacts in the neoforge repo.
    let legacy = v.starts_with(&format!("{mc}-"));
    let (artifact, repo) = if legacy { ("forge", "forge") } else { ("neoforge", "neoforge") };
    let fname = format!("{artifact}-{v}-installer.jar");
    mojang::validate_single_segment(&fname)?;
    let url = format!(
        "https://maven.neoforged.net/releases/net/neoforged/{repo}/{v}/{fname}"
    );
    let sha1 = fetch_maven_sha1(&url).await?;
    let dest = cache.join(&fname);
    mojang::download_file(
        app,
        &url,
        &dest,
        "loader",
        &fname,
        Some(&sha1),
    )
    .await?;
    run_installer(app, &dest, &before, java_major).await
}
/// NeoForge builds are named after the game version without its "1." (21.1.x is 1.21.1).
fn neoforge_for(versions: &[serde_json::Value], mc: &str) -> Vec<String> {
    let series = if mc.starts_with("1.") {
        let parts: Vec<&str> = mc.split('.').collect();
        if parts.len() >= 3 {
            parts[1..].join(".")
        } else {
            format!("{}.0", parts.get(1).copied().unwrap_or("0"))
        }
    } else {
        mc.to_string()
    };
    let prefix = format!("{series}.");
    versions
        .iter()
        .filter_map(|x| x.as_str())
        .filter(|s| s.starts_with(&prefix))
        .map(str::to_string)
        .collect()
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct LoaderVersion {
    /// What install_loader takes as `want` (for Forge, the build without the game version).
    pub version: String,
    pub stable: bool,
    pub recommended: bool,
    /// Newest build, shown as "Latest" like the official download pages.
    pub latest: bool,
}

/// Loader builds for one game version, newest first, so players can pick an older installer.
pub async fn list_loader_versions(mc: &str, loader: &str) -> Result<Vec<LoaderVersion>, String> {
    mojang::validate_single_segment(mc)?;
    let mut out: Vec<LoaderVersion> = match loader {
        "fabric" | "quilt" => {
            let base = if loader == "fabric" { "https://meta.fabricmc.net/v2/versions" } else { "https://meta.quiltmc.org/v3/versions" };
            // An unsupported (old) version answers 404 or a non-array; treat it as "no builds".
            let body: serde_json::Value = mojang::fetch_json_retry(&format!("{base}/loader/{mc}"), "loader list")
                .await
                .unwrap_or(serde_json::Value::Null);
            let list = body.as_array().cloned().unwrap_or_default();
            list.iter()
                .filter_map(|e| e.get("loader"))
                .filter_map(|l| {
                    let v = l.get("version")?.as_str()?.to_string();
                    // Fabric's "stable" flag marks only the one build its installer picks; every
                    // older release says false. Stability comes from the name, the flag means "recommended".
                    let recommended = l.get("stable").and_then(|s| s.as_bool()).unwrap_or(false);
                    Some(LoaderVersion { stable: !is_prerelease(&v), recommended, latest: false, version: v })
                })
                .collect()
        }
        "forge" => {
            let base = "https://maven.minecraftforge.net/net/minecraftforge/forge";
            let xml = mojang::fetch_text_retry(&format!("{base}/maven-metadata.xml"), "Failed to load the Forge version list").await?;
            let prefix = format!("{mc}-");
            let promos: serde_json::Value = mojang::fetch_json_retry(
                "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
                "Failed to load the Forge version list",
            )
            .await
            .unwrap_or(serde_json::Value::Null);
            let recommended = promos.pointer(&format!("/promos/{mc}-recommended")).and_then(|v| v.as_str()).map(str::to_string);
            let latest = promos.pointer(&format!("/promos/{mc}-latest")).and_then(|v| v.as_str()).map(str::to_string);
            xml.split("<version>")
                .skip(1)
                .filter_map(|c| c.find("</version>").map(|e| c[..e].trim().to_string()))
                .filter(|v| v.starts_with(&prefix))
                .map(|v| {
                    let build = v[prefix.len()..].split('-').next().unwrap_or("").to_string();
                    LoaderVersion {
                        recommended: recommended.as_deref() == Some(build.as_str()),
                        latest: latest.as_deref() == Some(build.as_str()),
                        stable: true,
                        version: build,
                    }
                })
                .collect()
        }
        "neoforge" => {
            let parsed: serde_json::Value = mojang::fetch_json_retry(
                "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
                "Failed to load the NeoForge version list",
            )
            .await?;
            let versions = parsed.get("versions").and_then(|v| v.as_array()).ok_or("Failed to read the NeoForge version list")?;
            let mut builds: Vec<String> = neoforge_for(versions, mc);
            // NeoForge for 1.20.1 only exists in the older net/neoforged/forge repo.
            builds.extend(neoforge_legacy_builds(mc).await);
            builds
                .into_iter()
                .map(|v| LoaderVersion { stable: !is_prerelease(&v), recommended: false, latest: false, version: v })
                .collect()
        }
        _ => return Err(format!("Unsupported loader: {loader}")),
    };
    out.retain(|v| !v.version.is_empty() && mojang::validate_single_segment(&v.version).is_ok());
    out.sort_by_key(|v| std::cmp::Reverse(release_key(&v.version)));
    out.dedup_by(|a, b| a.version == b.version);
    if loader == "fabric" || loader == "quilt" {
        keep_recent_series(&mut out);
    }
    if !out.iter().any(|v| v.latest) {
        // "Latest" is the newest release; betas only count when nothing has shipped yet.
        let i = out.iter().position(|v| v.stable).unwrap_or(0);
        if let Some(b) = out.get_mut(i) {
            b.latest = true;
        }
    }
    // Fabric, Quilt and NeoForge installers default to the newest stable build. Forge only
    // recommends what its promotions list says, so an unpromoted version gets no badge.
    if loader != "forge" && !out.iter().any(|v| v.recommended) {
        if let Some(first) = out.iter_mut().find(|v| v.stable) {
            first.recommended = true;
        }
    }
    Ok(out)
}

/// Fabric and Quilt list every loader ever built for every game version, back to 2018, and
/// the oldest ones crash on current releases. New loaders stay compatible with old games, so
/// only the newest three 0.X series are offered.
fn keep_recent_series(out: &mut Vec<LoaderVersion>) {
    let series = |v: &LoaderVersion| numeric_key(&v.version).into_iter().take(2).collect::<Vec<_>>();
    let mut tops: Vec<Vec<u64>> = out.iter().filter(|v| v.stable).map(series).collect();
    tops.dedup();
    if let Some(floor) = tops.get(2.min(tops.len().saturating_sub(1))).cloned() {
        out.retain(|v| series(v) >= floor);
    }
}

pub async fn install_loader<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mc: &str,
    loader: &str,
    want: Option<&str>,
) -> Result<String, String> {
    mojang::ensure_version_installed(app, mc).await?;
    match loader {
        "fabric" => install_fabric(app, mc, want).await,
        "quilt" => install_quilt(app, mc, want).await,
        "forge" => install_forge(app, mc, want).await,
        "neoforge" => install_neoforge(app, mc, want).await,
        _ => Err(format!("Unsupported loader: {loader}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_sort_above_their_betas() {
        let mut v = vec!["0.19.5", "0.20.0-beta.9", "0.20.0", "0.20.0-beta.10", "0.14.0+build.12"];
        v.sort_by_key(|x| std::cmp::Reverse(release_key(x)));
        assert_eq!(v, ["0.20.0", "0.20.0-beta.10", "0.20.0-beta.9", "0.19.5", "0.14.0+build.12"]);
        assert!(is_prerelease("21.1.0-beta") && !is_prerelease("21.1.77") && !is_prerelease("1.20.1-47.1.106"));
    }

    #[test]
    fn old_fabric_series_are_hidden() {
        let mk = |v: &str| LoaderVersion { version: v.into(), stable: !is_prerelease(v), recommended: false, latest: false };
        let mut v: Vec<_> = ["0.21.0-beta.1", "0.20.1", "0.19.2", "0.19.0", "0.18.4", "0.17.3", "0.1.0.48"].map(mk).into();
        keep_recent_series(&mut v);
        let names: Vec<_> = v.iter().map(|b| b.version.as_str()).collect();
        assert_eq!(names, ["0.21.0-beta.1", "0.20.1", "0.19.2", "0.19.0", "0.18.4"]);
    }

    fn list(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // Network: cargo test --bins loader_builds_are_listed -- --ignored
    #[tokio::test]
    #[ignore]
    async fn loader_builds_are_listed() {
        // RIME_LOADERS=forge,neoforge checks a subset when one meta server is down.
        let only = std::env::var("RIME_LOADERS").unwrap_or_default();
        for loader in ["fabric", "quilt", "forge", "neoforge"] {
            if !only.is_empty() && !only.split(',').any(|x| x == loader) {
                continue;
            }
            let v = list_loader_versions("1.21.1", loader).await.unwrap();
            assert!(!v.is_empty(), "{loader}");
            assert_eq!(v.iter().filter(|b| b.recommended).count(), 1, "{loader}");
            println!("{loader}: {} builds, newest {}, recommended {}", v.len(), v[0].version, v.iter().find(|b| b.recommended).unwrap().version);
            let rec = v.iter().find(|b| b.recommended).unwrap();
            assert!(rec.stable, "{loader}: recommended {} must be a release", rec.version);
            // Every loader keeps many proper releases; a list of one means stability was misread.
            assert!(v.iter().filter(|b| b.stable).count() > 3, "{loader}: too few releases");
            // Newest first, and a release never sits below an older build.
            let releases: Vec<_> = v.iter().filter(|b| b.stable).map(|b| release_key(&b.version)).collect();
            assert!(releases.windows(2).all(|w| w[0] >= w[1]), "{loader}: out of order");
            println!("  {:?}", v.iter().take(6).map(|b| format!("{}{}{}", b.version, if b.stable { "" } else { " (beta)" }, if b.recommended { " *" } else { "" })).collect::<Vec<_>>());
        }
    }

    // Older versions must never error: unsupported loaders return an empty list, not a failure.
    #[tokio::test]
    #[ignore]
    async fn old_versions_never_error() {
        for mc in ["1.7.10", "1.8.9", "1.12.2", "1.16.5", "1.20.1"] {
            for loader in ["fabric", "quilt", "forge", "neoforge"] {
                let v = list_loader_versions(mc, loader).await.unwrap_or_else(|e| panic!("{loader} {mc} errored: {e}"));
                println!("{mc:8} {loader:9} -> {} builds{}", v.len(), v.first().map(|b| format!(" (newest {})", b.version)).unwrap_or_default());
            }
        }
        // Fabric and Quilt do not exist below 1.14.
        assert!(list_loader_versions("1.8.9", "fabric").await.unwrap().is_empty());
        assert!(list_loader_versions("1.8.9", "quilt").await.unwrap().is_empty());
        // NeoForge 1.20.1 comes from the legacy forge repo.
        let neo = list_loader_versions("1.20.1", "neoforge").await.unwrap();
        assert!(neo.iter().any(|b| b.version.starts_with("1.20.1-")), "neoforge 1.20.1 missing");
        // Forge covers very old versions.
        assert!(!list_loader_versions("1.7.10", "forge").await.unwrap().is_empty());
    }

    #[test]
    fn pick_forge_matches_exact_build() {
        let v = list(&["1.20.1-47.2.01", "1.20.1-47.2.1", "1.7.10-10.13.4.1614-1.7.10"]);
        assert_eq!(pick_forge(&v, "1.20.1", "47.2.0"), None);
        assert_eq!(pick_forge(&v, "1.20.1", "47.2.1").as_deref(), Some("1.20.1-47.2.1"));
        assert_eq!(
            pick_forge(&v, "1.7.10", "10.13.4.1614").as_deref(),
            Some("1.7.10-10.13.4.1614-1.7.10")
        );
        assert_eq!(pick_forge(&v, "1.20.2", "47.2.1"), None);
    }

    #[test]
    fn pick_exact_returns_none_when_missing() {
        let v = list(&["0.16.9", "0.16.10"]);
        assert_eq!(pick_exact(&v, "0.16.9").as_deref(), Some("0.16.9"));
        assert_eq!(pick_exact(&v, "0.16"), None);
        assert_eq!(pick_exact(&[], "0.16.9"), None);
    }
}
