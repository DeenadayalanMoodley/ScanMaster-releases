//! Gives the launcher what a Windows program normally has: version information (name, company, version) and a
//! manifest. A tiny program with neither, that starts another program, is what Windows Defender's
//! machine-learning check distrusts (it called this launcher Trojan:Win32/Bearfoos.A!ml, wrongly).
//!
//! The resources are compiled with `rc.exe` from the Windows SDK. If that is not installed the build goes on
//! without them (a warning is printed): the launcher works the same, it just has no version information.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RC") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    versions.sort();
    versions.reverse();
    for dir in versions {
        let rc = dir.join("x64").join("rc.exe");
        if rc.is_file() {
            return Some(rc);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=launcher.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts: Vec<u32> = version.split(['.', '-']).filter_map(|p| p.parse().ok()).collect();
    parts.resize(4, 0);
    let (a, b, c, d) = (parts[0], parts[1], parts[2], parts[3]);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("launcher.manifest");
    let rc_text = format!(
        r#"1 24 "{manifest}"
1 VERSIONINFO
 FILEVERSION {a},{b},{c},{d}
 PRODUCTVERSION {a},{b},{c},{d}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0
 FILEOS 0x40004L
 FILETYPE 0x1L
 FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Deenadayalan Moodley\0"
      VALUE "FileDescription", "ScanMaster\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "InternalName", "ScanMaster\0"
      VALUE "LegalCopyright", "Copyright (C) 2026 Deenadayalan Moodley. All rights reserved.\0"
      VALUE "OriginalFilename", "ScanMaster.exe\0"
      VALUE "ProductName", "ScanMaster\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 0x04B0
  END
END
"#,
        manifest = manifest.to_string_lossy().replace('\\', "\\\\"),
    );
    let rc_path = out_dir.join("launcher.rc");
    let res_path = out_dir.join("launcher.res");
    std::fs::write(&rc_path, rc_text).expect("write launcher.rc");
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) not found: the launcher is built without version information");
        return;
    };
    let status = Command::new(rc).arg("/nologo").arg("/fo").arg(&res_path).arg(&rc_path).status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", res_path.display()),
        _ => println!("cargo:warning=rc.exe failed: the launcher is built without version information"),
    }
}
