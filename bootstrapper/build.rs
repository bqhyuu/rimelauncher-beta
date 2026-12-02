use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../src-tauri/icons/icon.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = manifest_dir.join("..").join("src-tauri").join("icons").join("icon.ico");
    if !ico.is_file() {
        return;
    }

    let manifest_path = out_dir.join("bootstrap.manifest");
    let manifest_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="0.2.0.0" processorArchitecture="*" name="RimeLauncher.Bootstrap" type="win32"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2,System</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;
    let _ = fs::write(&manifest_path, manifest_xml);

    let rc_path = out_dir.join("bootstrap.rc");
    let ico_esc = ico.to_string_lossy().replace('\\', "\\\\");
    let man_esc = manifest_path.to_string_lossy().replace('\\', "\\\\");
    // A small downloader with no publisher metadata is a classic AV heuristic hit;
    // VERSIONINFO makes the binary identifiable to Defender and SmartScreen.
    let ver = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_default();
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_default();
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_default();
    let rc_body = format!(
        r#"1 ICON "{ico_esc}"
1 24 "{man_esc}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "bqhyuu (snowy.tsuki)"
      VALUE "FileDescription", "RimeLauncher Setup"
      VALUE "FileVersion", "{ver}"
      VALUE "InternalName", "rimelauncher-bootstrap"
      VALUE "LegalCopyright", "Copyright (C) 2026 bqhyuu (snowy.tsuki)"
      VALUE "OriginalFilename", "RimeLauncher-Bootstrap.exe"
      VALUE "ProductName", "RimeLauncher"
      VALUE "ProductVersion", "{ver}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    if fs::write(&rc_path, rc_body).is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let res_obj = out_dir.join("bootstrap_res.o");
    let res_lib = out_dir.join("bootstrap_res.res");

    if target_env == "gnu" {
        let ok = Command::new("x86_64-w64-mingw32-windres")
            .args([
                "-i",
                &rc_path.to_string_lossy(),
                "-o",
                &res_obj.to_string_lossy(),
                "-O",
                "coff",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", res_obj.display());
        }
    } else if target_env == "msvc" {
        let ok = Command::new("rc.exe")
            .args(["/nologo", "/fo", &res_lib.to_string_lossy(), &rc_path.to_string_lossy()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", res_lib.display());
        }
    }
}
