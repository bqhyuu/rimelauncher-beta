//! Deterministic Minecraft / JVM / Mod-loader crash diagnosis engine.
//!
//! Only reports a diagnosis when exact, verifiable error signatures appear in
//! the game log, always returning the verbatim evidence lines from the log.

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct CrashDiagnosis {
    pub code: &'static str,
    pub severity: &'static str,
    pub title: String,
    pub summary: String,
    pub fix: String,
    pub evidence: Vec<String>,
    pub action_id: Option<&'static str>,
    pub action_label: Option<String>,
}

fn collect_evidence(lines: &[&str], predicate: impl Fn(&str) -> bool, max: usize) -> Vec<String> {
    lines
        .iter()
        .filter(|l| predicate(l))
        .take(max)
        .map(|l| l.trim().to_string())
        .collect()
}

fn java_major_from_class_version(class_ver: u32) -> Option<u32> {
    // Java class file major version = Java release + 44 (52=Java 8, 61=Java 17, 65=Java 21).
    if class_ver >= 52 {
        Some(class_ver - 44)
    } else {
        None
    }
}

fn extract_class_file_version(log: &str) -> Option<u32> {
    let idx = log.find("class file version ")?;
    let rest = &log[idx + "class file version ".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

fn extract_quoted_tokens(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let mut rest = line.as_str();
        while let Some(start) = rest.find('\'') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('\'') {
                let tok = after[..end].trim();
                if !tok.is_empty() && tok.len() <= 64 && !out.contains(&tok.to_string()) {
                    out.push(tok.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    out
}

fn extract_mixin_config(lines: &[String]) -> Option<String> {
    for line in lines {
        for word in line.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '\'' | '"' | ':' | ',')) {
            if word.ends_with(".mixins.json") || word.ends_with("mixins.json") {
                return Some(word.to_string());
            }
        }
    }
    None
}

pub fn diagnose(log: &str, lang: &str) -> CrashDiagnosis {
    let vi = lang.eq_ignore_ascii_case("vi");
    let lines: Vec<&str> = log.lines().collect();

    // Out of Memory
    if log.contains("java.lang.OutOfMemoryError") {
        let ev = collect_evidence(
            &lines,
            |l| l.contains("OutOfMemoryError") || l.contains("Java heap space") || l.contains("Metaspace"),
            4,
        );
        return CrashDiagnosis {
            code: "oom",
            severity: "error",
            title: if vi { "Thiếu bộ nhớ RAM (OutOfMemoryError)".into() } else { "Out of Memory (OutOfMemoryError)".into() },
            summary: if vi {
                "Minecraft đã dùng hết lượng RAM cấp phát nên JVM buộc phải dừng."
            } else {
                "Minecraft exhausted its allocated RAM and the JVM terminated."
            }
            .into(),
            fix: if vi {
                "Tăng RAM thêm 2 GB (ví dụ 6-8 GB nếu dùng nhiều mod/shader) rồi chạy lại."
            } else {
                "Increase allocated RAM by 2 GB (6-8 GB recommended for modded setups) and relaunch."
            }
            .into(),
            evidence: ev,
            action_id: Some("increase_ram"),
            action_label: Some(if vi { "Tăng RAM (+2 GB)".into() } else { "Increase RAM (+2 GB)".into() }),
        };
    }

    // Java Version Mismatch
    if log.contains("UnsupportedClassVersionError") || log.contains("has been compiled by a more recent version of the Java Runtime") {
        let ev = collect_evidence(
            &lines,
            |l| l.contains("UnsupportedClassVersionError") || l.contains("class file version"),
            4,
        );
        let req_java = extract_class_file_version(log).and_then(java_major_from_class_version);
        let summary = match (vi, req_java) {
            (true, Some(j)) => format!("Phiên bản game hoặc mod này yêu cầu tối thiểu Java {j}, nhưng đang chạy bản Java cũ hơn."),
            (false, Some(j)) => format!("This Minecraft version or mod requires at least Java {j}, but an older Java runtime was used."),
            (true, None) => "Phiên bản Java hiện tại quá cũ so với phiên bản Minecraft hoặc mod đang chọn.".into(),
            (false, None) => "The active Java runtime is too old for this Minecraft version or mod.".into(),
        };
        return CrashDiagnosis {
            code: "java_version",
            severity: "error",
            title: if vi { "Sai phiên bản Java (UnsupportedClassVersionError)".into() } else { "Java Version Mismatch".into() },
            summary,
            fix: if vi {
                "Chuyển về chế độ Java tự động (Temurin JRE) để launcher tự tải đúng phiên bản Java."
            } else {
                "Switch back to Auto managed Temurin JRE so RimeLauncher picks the exact Java version."
            }
            .into(),
            evidence: ev,
            action_id: Some("auto_java"),
            action_label: Some(if vi { "Dùng Java tự động".into() } else { "Use Auto Java".into() }),
        };
    }

    // Duplicate Mods
    if log.contains("DuplicateModsFoundException")
        || log.contains("Found duplicate mod")
        || log.contains("Duplicate mod ID")
        || log.contains("duplicate mods found")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("Duplicate")
                    || l.contains("duplicate")
                    || l.contains(".jar")
            },
            4,
        );
        return CrashDiagnosis {
            code: "duplicate_mod",
            severity: "error",
            title: if vi { "Phát hiện Mod bị trùng lặp".into() } else { "Duplicate Mod Detected".into() },
            summary: if vi {
                "Có 2 file .jar của cùng một mod đang nằm trong thư mục mods."
            } else {
                "Two .jar files providing the same mod ID are present in your mods folder."
            }
            .into(),
            fix: if vi {
                "Dùng chức năng Dọn trùng lặp để tự động giữ bản mới nhất và chuyển bản cũ vào thùng rác."
            } else {
                "Run Clean duplicates to keep the newest copy and move older copies to trash."
            }
            .into(),
            evidence: ev,
            action_id: Some("dedupe_mods"),
            action_label: Some(if vi { "Dọn mod trùng lặp".into() } else { "Clean duplicates".into() }),
        };
    }

    // Fabric / Quilt Mod Resolution
    if log.contains("ModResolutionException")
        || log.contains("Incompatible mod set!")
        || log.contains("Incompatible mods found!")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                let low = l.to_ascii_lowercase();
                low.contains("incompatible mod")
                    || low.contains("requires ")
                    || low.contains("install ")
                    || low.contains("replace ")
                    || low.contains("modresolutionexception")
                    || low.contains("could not find required mod")
            },
            5,
        );
        let mods = extract_quoted_tokens(&ev);
        let mod_hint = if mods.is_empty() {
            String::new()
        } else {
            format!(" ({})", mods.into_iter().take(4).collect::<Vec<_>>().join(", "))
        };
        return CrashDiagnosis {
            code: "fabric_mod_resolution",
            severity: "error",
            title: if vi {
                format!("Thiếu hoặc xung đột Mod Fabric/Quilt{mod_hint}")
            } else {
                format!("Fabric/Quilt Mod Dependency Error{mod_hint}")
            },
            summary: if vi {
                "Mod loader không thể khởi chạy vì thiếu mod phụ thuộc (dependency) hoặc sai phiên bản Minecraft."
            } else {
                "The mod loader stopped due to a missing dependency or version mismatch between mods."
            }
            .into(),
            fix: if vi {
                "Xem dòng bằng chứng bên dưới, cài thêm mod còn thiếu hoặc tắt mod không tương thích trong Thư viện."
            } else {
                "Check the evidence lines below, install the missing dependency, or disable the incompatible mod in Library."
            }
            .into(),
            evidence: ev,
            action_id: Some("open_mods"),
            action_label: Some(if vi { "Mở Thư viện Mod".into() } else { "Open Mod Library".into() }),
        };
    }

    // Forge / NeoForge Dependency or Mod Loading Error
    if log.contains("Missing or unsupported mandatory dependencies")
        || log.contains("ModLoadingException")
        || log.contains("ModFileLoadingException")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("Mod ID:")
                    || l.contains("Missing or unsupported")
                    || l.contains("ModLoadingException")
                    || l.contains("ModFileLoadingException")
                    || l.contains("has failed to load correctly")
            },
            5,
        );
        let mods = extract_quoted_tokens(&ev);
        let mod_hint = if mods.is_empty() {
            String::new()
        } else {
            format!(" ({})", mods.into_iter().take(4).collect::<Vec<_>>().join(", "))
        };
        return CrashDiagnosis {
            code: "forge_mod_loading",
            severity: "error",
            title: if vi {
                format!("Lỗi tải Mod Forge/NeoForge{mod_hint}")
            } else {
                format!("Forge/NeoForge Mod Loading Error{mod_hint}")
            },
            summary: if vi {
                "Một mod Forge/NeoForge bị thiếu thư viện phụ thuộc hoặc gặp lỗi khi nạp."
            } else {
                "A Forge/NeoForge mod failed to load or is missing a mandatory dependency."
            }
            .into(),
            fix: if vi {
                "Kiểm tra đúng Mod ID trong phần bằng chứng rồi cập nhật hoặc tắt mod gây lỗi trong Thư viện."
            } else {
                "Check the Mod ID in the evidence below and update or disable the failing mod in Library."
            }
            .into(),
            evidence: ev,
            action_id: Some("open_mods"),
            action_label: Some(if vi { "Mở Thư viện Mod".into() } else { "Open Mod Library".into() }),
        };
    }

    // Mixin / Coremod Crash
    if log.contains("MixinApplyError")
        || log.contains("MixinTransformerError")
        || log.contains("Critical injection failure")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("MixinApplyError")
                    || l.contains("MixinTransformerError")
                    || l.contains("Critical injection failure")
                    || l.contains("mixins.json")
            },
            5,
        );
        let cfg = extract_mixin_config(&ev);
        let title = match (vi, &cfg) {
            (true, Some(c)) => format!("Xung đột Mixin tại {c}"),
            (false, Some(c)) => format!("Mixin Conflict in {c}"),
            (true, None) => "Xung đột Mixin giữa các Mod".into(),
            (false, None) => "Mod Mixin Injection Failure".into(),
        };
        return CrashDiagnosis {
            code: "mixin",
            severity: "error",
            title,
            summary: if vi {
                "Một mod không tương thích với phiên bản Minecraft hiện tại hoặc xung đột Mixin với mod khác."
            } else {
                "A mod failed to patch Minecraft bytecode due to a version mismatch or conflict with another mod."
            }
            .into(),
            fix: if vi {
                "Tắt tạm mod tương ứng với file mixins.json ở dòng bằng chứng hoặc cập nhật bản mới hơn."
            } else {
                "Disable or update the mod associated with the mixins.json shown in the evidence below."
            }
            .into(),
            evidence: ev,
            action_id: Some("open_mods"),
            action_label: Some(if vi { "Mở Thư viện Mod".into() } else { "Open Mod Library".into() }),
        };
    }

    // OpenGL / GPU Driver Crash
    if log.contains("GLFW error")
        || log.contains("The driver does not appear to support OpenGL")
        || log.contains("Pixel format not accelerated")
        || log.contains("nvoglv64.dll")
        || log.contains("atio6axx.dll")
        || log.contains("ig7icd64.dll")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("GLFW error")
                    || l.contains("OpenGL")
                    || l.contains("Pixel format")
                    || l.contains("nvoglv64")
                    || l.contains("atio6axx")
                    || l.contains("ig7icd64")
            },
            4,
        );
        return CrashDiagnosis {
            code: "opengl",
            severity: "error",
            title: if vi { "Lỗi Driver Đồ hoạ / OpenGL".into() } else { "GPU Driver / OpenGL Error".into() },
            summary: if vi {
                "Driver card màn hình hiện tại không hỗ trợ OpenGL yêu cầu hoặc bị crash khi khởi tạo cửa sổ game."
            } else {
                "Your graphics driver failed to initialize OpenGL or crashed inside the GPU driver."
            }
            .into(),
            fix: if vi {
                "Cập nhật driver GPU (NVIDIA/AMD/Intel) hoặc tắt tạm Shader nặng nếu đang bật."
            } else {
                "Update your GPU driver (NVIDIA/AMD/Intel) or temporarily disable heavy shaderpacks."
            }
            .into(),
            evidence: ev,
            action_id: None,
            action_label: None,
        };
    }

    // Corrupted JAR / ZIP
    if log.contains("ZipException")
        || log.contains("invalid CEN header")
        || log.contains("invalid LOC header")
        || log.contains("error in opening zip file")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("ZipException")
                    || l.contains("CEN header")
                    || l.contains("LOC header")
                    || l.contains("opening zip file")
            },
            4,
        );
        return CrashDiagnosis {
            code: "corrupt_jar",
            severity: "error",
            title: if vi { "Tệp .jar / .zip bị hỏng".into() } else { "Corrupted .jar / .zip File".into() },
            summary: if vi {
                "Một tệp mod hoặc thư viện bị tải lỗi/hỏng cấu trúc ZIP nên Java không đọc được."
            } else {
                "A mod or library archive is corrupted or incomplete and cannot be opened by Java."
            }
            .into(),
            fix: if vi {
                "Xoá và tải lại tệp .jar được nêu trong bằng chứng."
            } else {
                "Remove and re-download the .jar file referenced in the evidence."
            }
            .into(),
            evidence: ev,
            action_id: Some("open_mods"),
            action_label: Some(if vi { "Mở Thư viện Mod".into() } else { "Open Mod Library".into() }),
        };
    }

    // Missing Class / Method (Mod API mismatch)
    if log.contains("NoClassDefFoundError")
        || log.contains("NoSuchMethodError")
        || log.contains("NoSuchFieldError")
    {
        let ev = collect_evidence(
            &lines,
            |l| {
                l.contains("NoClassDefFoundError")
                    || l.contains("NoSuchMethodError")
                    || l.contains("NoSuchFieldError")
            },
            4,
        );
        return CrashDiagnosis {
            code: "api_mismatch",
            severity: "error",
            title: if vi { "Xung đột phiên bản Mod / Thiếu thư viện".into() } else { "Mod API Mismatch / Missing Library".into() },
            summary: if vi {
                "Một mod gọi tới lớp/hàm không tồn tại - thường do mod viết cho phiên bản Minecraft khác hoặc thiếu API đi kèm (như Fabric API, Architectury, Cloth Config)."
            } else {
                "A mod referenced a missing class or method - usually caused by a wrong Minecraft version or missing library mod (e.g. Fabric API, Architectury)."
            }
            .into(),
            fix: if vi {
                "Kiểm tra các mod mới cài gần đây và đảm bảo đúng phiên bản Minecraft + đã cài đủ mod thư viện."
            } else {
                "Verify recently added mods match your Minecraft version and required API mods are installed."
            }
            .into(),
            evidence: ev,
            action_id: Some("open_mods"),
            action_label: Some(if vi { "Mở Thư viện Mod".into() } else { "Open Mod Library".into() }),
        };
    }

    // Generic Fatal / Exception check (so we never claim "OK" if there's an unhandled FATAL)
    let fatal_ev = collect_evidence(
        &lines,
        |l| l.contains("/FATAL]") || l.contains("---- Minecraft Crash Report ----") || l.contains("A fatal error has been detected"),
        4,
    );
    if !fatal_ev.is_empty() {
        return CrashDiagnosis {
            code: "fatal_generic",
            severity: "warn",
            title: if vi { "Phát hiện lỗi nghiêm trọng trong log".into() } else { "Fatal Error Detected in Log".into() },
            summary: if vi {
                "Minecraft ghi nhận lỗi dừng đột ngột nhưng không thuộc nhóm lỗi phổ biến tự động nhận diện."
            } else {
                "Minecraft recorded a fatal error that does not match a known automatic rule."
            }
            .into(),
            fix: if vi {
                "Lọc mục Lỗi (Errors) bên dưới hoặc sao chép log để kiểm tra chi tiết stacktrace."
            } else {
                "Filter by Errors below or copy the log to inspect the full stacktrace."
            }
            .into(),
            evidence: fatal_ev,
            action_id: None,
            action_label: None,
        };
    }

    CrashDiagnosis {
        code: "none",
        severity: "ok",
        title: if vi { "Không phát hiện lỗi crash nghiêm trọng".into() } else { "No Fatal Crash Detected".into() },
        summary: if vi {
            "Log hiện tại không chứa dấu hiệu crash từ JVM, OpenGL hay Mod Loader."
        } else {
            "This log contains no fatal JVM, OpenGL, or mod loader crash signatures."
        }
        .into(),
        fix: String::new(),
        evidence: Vec::new(),
        action_id: None,
        action_label: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnoses_oom_accurately() {
        let log = "[12:00:01] [Render thread/ERROR]: java.lang.OutOfMemoryError: Java heap space\n";
        let d = diagnose(log, "vi");
        assert_eq!(d.code, "oom");
        assert_eq!(d.action_id, Some("increase_ram"));
        assert!(!d.evidence.is_empty());
    }

    #[test]
    fn diagnoses_java_version_and_extracts_major() {
        let log = "java.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0";
        let d = diagnose(log, "vi");
        assert_eq!(d.code, "java_version");
        assert!(d.summary.contains("Java 21"), "expected Java 21 in: {}", d.summary);
        assert_eq!(d.action_id, Some("auto_java"));
    }

    #[test]
    fn diagnoses_fabric_missing_dep() {
        let log = "net.fabricmc.loader.impl.FormattedException: Incompatible mods found!\n - Mod 'sodium' (Sodium) requires version 0.100.0 or later of mod 'fabric-api', which is missing!";
        let d = diagnose(log, "en-US");
        assert_eq!(d.code, "fabric_mod_resolution");
        assert!(d.title.contains("sodium"));
        assert!(d.title.contains("fabric-api"));
    }

    #[test]
    fn diagnoses_mixin_and_extracts_config() {
        let log = "org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: An unexpected critical error was encountered\nCaused by: org.spongepowered.asm.mixin.throwables.MixinApplyError: Mixin [iris.mixins.json:MixinGameRenderer] failed";
        let d = diagnose(log, "vi");
        assert_eq!(d.code, "mixin");
        assert!(d.title.contains("iris.mixins.json"));
    }

    #[test]
    fn clean_log_reports_none() {
        let log = "[12:00:00] [Render thread/INFO]: Setting user: Steve\n[12:00:02] [Render thread/INFO]: Backend library: LWJGL version 3.3.3";
        let d = diagnose(log, "vi");
        assert_eq!(d.code, "none");
        assert_eq!(d.severity, "ok");
    }
}
