//! Deep integration with Minecraft's `options.txt` - reads & updates game
//! settings (FOV, Render Distance, Simulation Distance, Max FPS, Gamma,
//! Graphics Mode, Language) while preserving all other lines untouched.

use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct McOptions {
    pub render_distance: u32,
    pub simulation_distance: u32,
    pub max_fps: u32,
    /// Displayed in degrees (30..=110); stored in options.txt as `(deg - 70) / 40`.
    pub fov_deg: u32,
    /// 0.0 (Moody) .. 1.0 (Bright) .. 5.0 (Fullbright).
    pub gamma: f64,
    /// 0 = Fast, 1 = Fancy, 2 = Fabulous.
    pub graphics_mode: u32,
    pub enable_vsync: bool,
    pub lang: String,
    #[serde(default = "d_prioritize_chunk")]
    pub prioritize_chunk_updates: u32,
    #[serde(default = "d_biome_blend")]
    pub biome_blend_radius: u32,
    #[serde(default = "d_entity_dist")]
    pub entity_distance_scaling: f64,
    #[serde(default = "d_cloud_range")]
    pub cloud_range: u32,
    #[serde(default = "d_true_opt")]
    pub entity_shadows: bool,
    #[serde(default = "d_true_opt")]
    pub ambient_occlusion: bool,
    #[serde(default = "d_true_opt")]
    pub render_clouds: bool,
    #[serde(default)]
    pub particles: u32,
    #[serde(default = "d_mipmap")]
    pub mipmap_levels: u32,
    #[serde(default)]
    pub exists: bool,
}

fn d_prioritize_chunk() -> u32 {
    1
}
fn d_biome_blend() -> u32 {
    2
}
fn d_entity_dist() -> f64 {
    0.75
}
fn d_cloud_range() -> u32 {
    32
}
fn d_true_opt() -> bool {
    true
}
fn d_mipmap() -> u32 {
    4
}

impl Default for McOptions {
    fn default() -> Self {
        Self {
            render_distance: 12,
            simulation_distance: 8,
            max_fps: 120,
            fov_deg: 70,
            gamma: 1.0,
            graphics_mode: 1,
            enable_vsync: true,
            lang: "en_us".into(),
            prioritize_chunk_updates: 1,
            biome_blend_radius: 2,
            entity_distance_scaling: 0.75,
            cloud_range: 32,
            entity_shadows: true,
            ambient_occlusion: true,
            render_clouds: true,
            particles: 0,
            mipmap_levels: 4,
            exists: false,
        }
    }
}

pub fn options_path() -> PathBuf {
    store::active_game_dir().join("options.txt")
}

pub fn launcher_to_mc_lang(lang: &str) -> &'static str {
    match lang {
        "vi" => "vi_vn",
        "en-GB" => "en_gb",
        "ja" => "ja_jp",
        "ko" => "ko_kr",
        "zh-CN" => "zh_cn",
        "zh-TW" => "zh_tw",
        "es" => "es_es",
        "fr" => "fr_fr",
        "de" => "de_de",
        "ru" => "ru_ru",
        "pt-BR" => "pt_br",
        "id" => "id_id",
        "th" => "th_th",
        "tr" => "tr_tr",
        "pl" => "pl_pl",
        "it" => "it_it",
        "nl" => "nl_nl",
        "uk" => "uk_ua",
        "sv" => "sv_se",
        _ => "en_us",
    }
}

fn parse_options_str(raw: &str) -> McOptions {
    let mut opts = McOptions {
        exists: true,
        ..Default::default()
    };
    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "renderDistance" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.render_distance = n.clamp(2, 32);
                }
            }
            "simulationDistance" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.simulation_distance = n.clamp(5, 32);
                }
            }
            "maxFps" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.max_fps = n.clamp(30, 260);
                }
            }
            "fov" => {
                if let Ok(f) = v.parse::<f64>() {
                    if f.is_finite() {
                        let deg = (70.0 + f * 40.0).round().clamp(30.0, 110.0) as u32;
                        opts.fov_deg = deg;
                    }
                }
            }
            "gamma" => {
                if let Ok(g) = v.parse::<f64>() {
                    if g.is_finite() {
                        opts.gamma = g.clamp(0.0, 5.0);
                    }
                }
            }
            "graphicsMode" => {
                if let Ok(m) = v.parse::<u32>() {
                    opts.graphics_mode = m.min(2);
                }
            }
            "enableVsync" => {
                opts.enable_vsync = v.eq_ignore_ascii_case("true");
            }
            "prioritizeChunkUpdates" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.prioritize_chunk_updates = n.min(2);
                }
            }
            "biomeBlendRadius" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.biome_blend_radius = n.min(7);
                }
            }
            "entityDistanceScaling" => {
                if let Ok(f) = v.parse::<f64>() {
                    if f.is_finite() {
                        opts.entity_distance_scaling = f.clamp(0.5, 5.0);
                    }
                }
            }
            "cloudRange" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.cloud_range = n.clamp(8, 64);
                }
            }
            "entityShadows" => {
                opts.entity_shadows = v.eq_ignore_ascii_case("true");
            }
            "ao" | "ambientOcclusion" => {
                let unq = v.trim_matches('"');
                opts.ambient_occlusion =
                    unq.eq_ignore_ascii_case("true") || unq == "1" || unq == "2";
            }
            "renderClouds" => {
                let unq = v.trim_matches('"');
                opts.render_clouds = !unq.eq_ignore_ascii_case("false");
            }
            "particles" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.particles = n.min(2);
                }
            }
            "mipmapLevels" => {
                if let Ok(n) = v.parse::<u32>() {
                    opts.mipmap_levels = n.min(4);
                }
            }
            "lang" if !v.is_empty() => {
                opts.lang = v.to_string();
            }
            _ => {}
        }
    }
    opts
}

fn patch_options_str(raw: &str, updates: &BTreeMap<&str, String>) -> String {
    let mut seen = BTreeMap::<&str, bool>::new();
    let mut out_lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        if let Some((k, _)) = line.split_once(':') {
            let key = k.trim();
            if let Some((&uk, uv)) = updates.get_key_value(key) {
                out_lines.push(format!("{uk}:{uv}"));
                seen.insert(uk, true);
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    for (&k, v) in updates {
        if !seen.contains_key(k) {
            out_lines.push(format!("{k}:{v}"));
        }
    }
    let mut out = out_lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn is_valid_mc_lang(s: &str) -> bool {
    (2..=16).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn render_options(opts: &McOptions, existing: &str) -> String {
    let fov_val = ((opts.fov_deg.clamp(30, 110) as f64) - 70.0) / 40.0;
    let mut updates = BTreeMap::new();
    updates.insert("renderDistance", opts.render_distance.clamp(2, 32).to_string());
    updates.insert(
        "simulationDistance",
        opts.simulation_distance.clamp(5, 32).to_string(),
    );
    updates.insert("maxFps", opts.max_fps.clamp(30, 260).to_string());
    updates.insert("fov", format!("{fov_val:.2}"));
    let gamma_val = if opts.gamma.is_finite() {
        opts.gamma.clamp(0.0, 5.0)
    } else {
        1.0
    };
    updates.insert("gamma", format!("{gamma_val:.2}"));
    updates.insert("graphicsMode", opts.graphics_mode.min(2).to_string());
    updates.insert(
        "enableVsync",
        if opts.enable_vsync { "true" } else { "false" }.to_string(),
    );
    updates.insert(
        "prioritizeChunkUpdates",
        opts.prioritize_chunk_updates.min(2).to_string(),
    );
    updates.insert(
        "biomeBlendRadius",
        opts.biome_blend_radius.min(7).to_string(),
    );
    let eds = if opts.entity_distance_scaling.is_finite() {
        opts.entity_distance_scaling.clamp(0.5, 5.0)
    } else {
        0.75
    };
    updates.insert("entityDistanceScaling", format!("{eds:.2}"));
    updates.insert("cloudRange", opts.cloud_range.clamp(8, 64).to_string());
    updates.insert(
        "entityShadows",
        if opts.entity_shadows { "true" } else { "false" }.to_string(),
    );
    updates.insert(
        "ao",
        if opts.ambient_occlusion { "true" } else { "false" }.to_string(),
    );
    let existing_fast_clouds = existing.lines().any(|l| {
        l.split_once(':')
            .map(|(k, val)| {
                k.trim() == "renderClouds"
                    && val.trim().trim_matches('"').eq_ignore_ascii_case("fast")
            })
            .unwrap_or(false)
    });
    let clouds_val = if !opts.render_clouds {
        "\"false\""
    } else if existing_fast_clouds {
        "\"fast\""
    } else {
        "\"true\""
    };
    updates.insert("renderClouds", clouds_val.to_string());
    updates.insert("particles", opts.particles.min(2).to_string());
    updates.insert("mipmapLevels", opts.mipmap_levels.min(4).to_string());
    let norm_lang = opts.lang.trim().to_ascii_lowercase();
    if is_valid_mc_lang(&norm_lang) {
        updates.insert("lang", norm_lang);
    }
    patch_options_str(existing, &updates)
}

pub fn patch_cpu_options_str(existing: &str, opts: &McOptions) -> String {
    let mut updates = BTreeMap::new();
    updates.insert(
        "simulationDistance",
        opts.simulation_distance.clamp(5, 32).to_string(),
    );
    updates.insert(
        "prioritizeChunkUpdates",
        opts.prioritize_chunk_updates.min(2).to_string(),
    );
    updates.insert(
        "biomeBlendRadius",
        opts.biome_blend_radius.min(7).to_string(),
    );
    let eds = if opts.entity_distance_scaling.is_finite() {
        opts.entity_distance_scaling.clamp(0.5, 5.0)
    } else {
        0.75
    };
    updates.insert("entityDistanceScaling", format!("{eds:.2}"));
    updates.insert("cloudRange", opts.cloud_range.clamp(8, 64).to_string());
    patch_options_str(existing, &updates)
}

pub fn apply_cpu_options_at(path: &std::path::Path, opts: &McOptions) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existing = match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Could not read options.txt: {e}")),
    };
    let patched = patch_cpu_options_str(&existing, opts);
    store::write_bytes_atomic(path, patched.as_bytes())
}

#[tauri::command]
pub fn get_mc_options() -> McOptions {
    read_options_at(&options_path())
}

pub fn read_options_at(path: &std::path::Path) -> McOptions {
    match fs::read(path) {
        Ok(bytes) => parse_options_str(&String::from_utf8_lossy(&bytes)),
        Err(_) => McOptions {
            lang: launcher_to_mc_lang(&store::Settings::load().language).to_string(),
            ..Default::default()
        },
    }
}

pub fn write_options_at(path: &std::path::Path, opts: &McOptions) -> Result<McOptions, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existing = match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Could not read options.txt: {e}")),
    };
    let norm_lang = opts.lang.trim().to_ascii_lowercase();
    if !norm_lang.is_empty() && !is_valid_mc_lang(&norm_lang) {
        return Err("Invalid Minecraft language code".into());
    }
    let patched = render_options(opts, &existing);
    store::write_bytes_atomic(path, patched.as_bytes())?;
    Ok(read_options_at(path))
}

#[tauri::command]
pub fn set_mc_options(opts: McOptions) -> Result<McOptions, String> {
    crate::ensure_game_stopped_for_options(crate::minecraft_running())?;
    write_options_at(&options_path(), &opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_patch_preserves_unknown_keys() {
        let raw = "invertYMouse:false\nrenderDistance:8\nfov:0.0\nkey_key.jump:key.keyboard.space\n";
        let mut up = BTreeMap::new();
        up.insert("renderDistance", "16".to_string());
        up.insert("gamma", "5.00".to_string());
        let out = patch_options_str(raw, &up);
        assert!(out.contains("invertYMouse:false"));
        assert!(out.contains("key_key.jump:key.keyboard.space"));
        assert!(out.contains("renderDistance:16"));
        assert!(out.contains("gamma:5.00"));
        let parsed = parse_options_str(&out);
        assert_eq!(parsed.render_distance, 16);
        assert!((parsed.gamma - 5.0).abs() < 0.01);
    }

    #[test]
    fn valid_mc_lang_blocks_newline_and_colon_injection() {
        assert!(is_valid_mc_lang("vi_vn"));
        assert!(is_valid_mc_lang("en_us"));
        assert!(!is_valid_mc_lang("en_us\nautojump:true"));
        assert!(!is_valid_mc_lang("en:us"));
        assert!(!is_valid_mc_lang(""));
    }

    #[test]
    fn launcher_to_mc_lang_maps_all_supported_locales_and_fails_closed() {
        assert_eq!(launcher_to_mc_lang("en-US"), "en_us");
        assert_eq!(launcher_to_mc_lang("en-GB"), "en_gb");
        assert_eq!(launcher_to_mc_lang("vi"), "vi_vn");
        assert_eq!(launcher_to_mc_lang("zh-CN"), "zh_cn");
        assert_eq!(launcher_to_mc_lang("zh-TW"), "zh_tw");
        assert_eq!(launcher_to_mc_lang("id"), "id_id");
        assert_eq!(launcher_to_mc_lang("th"), "th_th");
        assert_eq!(launcher_to_mc_lang("tr"), "tr_tr");
        assert_eq!(launcher_to_mc_lang("pl"), "pl_pl");
        assert_eq!(launcher_to_mc_lang("it"), "it_it");
        assert_eq!(launcher_to_mc_lang("nl"), "nl_nl");
        assert_eq!(launcher_to_mc_lang("uk"), "uk_ua");
        assert_eq!(launcher_to_mc_lang("sv"), "sv_se");
        assert_eq!(launcher_to_mc_lang("unknown"), "en_us");
        assert_eq!(launcher_to_mc_lang(""), "en_us");
    }

    #[test]
    fn new_fields_round_trip_and_clamp() {
        let o = parse_options_str(
            "prioritizeChunkUpdates:1\nbiomeBlendRadius:2\nentityDistanceScaling:0.75\ncloudRange:32\n",
        );
        assert_eq!(o.prioritize_chunk_updates, 1);
        assert_eq!(o.biome_blend_radius, 2);
        assert!((o.entity_distance_scaling - 0.75).abs() < 1e-9);
        assert_eq!(o.cloud_range, 32);
    }

    #[test]
    fn unknown_keys_crlf_and_garbage_values_are_preserved() {
        let src = "myModSetting:hello\r\nbiomeBlendRadius:notanumber\r\nfancySetting:42\r\n";
        let parsed = parse_options_str(src);
        let written = render_options(&parsed, src);
        assert!(written.contains("myModSetting:hello"));
        assert!(written.contains("fancySetting:42"));
        assert_eq!(parsed.biome_blend_radius, McOptions::default().biome_blend_radius);
    }

    #[test]
    fn render_clouds_quotes_and_cpu_only_patch_preserve_visual_settings() {
        let disabled = parse_options_str("renderClouds:\"false\"\n");
        assert!(!disabled.render_clouds, "quoted false must parse as false");
        let off_out = render_options(&disabled, "renderClouds:\"true\"\n");
        assert!(off_out.contains("renderClouds:\"false\""));

        let fast = parse_options_str("renderClouds:\"fast\"\n");
        assert!(fast.render_clouds);
        let fast_out = render_options(&fast, "renderClouds:\"fast\"\n");
        assert!(fast_out.contains("renderClouds:\"fast\""));

        let cpu_patched = patch_cpu_options_str(
            "gamma:0.5\nrenderClouds:\"false\"\n",
            &McOptions {
                simulation_distance: 6,
                prioritize_chunk_updates: 1,
                biome_blend_radius: 2,
                entity_distance_scaling: 0.75,
                cloud_range: 32,
                ..Default::default()
            },
        );
        assert!(cpu_patched.contains("gamma:0.5"));
        assert!(cpu_patched.contains("renderClouds:\"false\""));
        assert!(!cpu_patched.contains("renderDistance:"));
        assert!(cpu_patched.contains("simulationDistance:6"));
    }

    #[test]
    fn nan_fov_and_gamma_do_not_corrupt_options() {
        let parsed = parse_options_str("fov:NaN\ngamma:NaN\n");
        assert!((30..=110).contains(&parsed.fov_deg), "NaN fov must not become 0");
        assert!(parsed.gamma.is_finite(), "NaN gamma must stay finite");

        let rendered = render_options(
            &McOptions {
                gamma: f64::NAN,
                ..Default::default()
            },
            "",
        );
        assert!(
            !rendered.contains("gamma:NaN"),
            "render_options must never emit gamma:NaN: {rendered}"
        );
        assert!(rendered.contains("gamma:1.00"));
    }
}
