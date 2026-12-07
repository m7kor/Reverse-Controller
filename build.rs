//! Embeds the app icon and version information into the Windows executable.
//!
//! Uses the Windows SDK resource compiler (`rc.exe`). Without it the build
//! still succeeds, just without the icon, so nobody is blocked by a missing
//! SDK component.
//!
//! This is the one place the project still runs another program, and it is
//! at build time only — the program itself starts no external tools. Putting a
//! resource section into an executable is what the resource compiler is
//! for; the standard library cannot do it, and the crates that can
//! (`winresource`, `embed-resource`) run a resource compiler too. Dropping
//! the icon would remove the last invocation.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    // Opt-in accessibility distribution: Windows also requires a trusted
    // Authenticode signature and installation in a protected location.
    if std::env::var_os("CARGO_FEATURE_UI_ACCESS").is_some() {
        println!("cargo:rustc-link-arg-bin=reverse-controller=/MANIFEST:EMBED,ID=1");
        // Windows can grant this requested accessibility token only when
        // the executable is Authenticode-signed and installed securely.
        // For administrator accounts, highestAvailable also matches our
        // existing normal-launch elevation policy. It is not SYSTEM and
        // does not enable the secure UAC or sign-in desktop.
        println!("cargo:rustc-link-arg-bin=reverse-controller=/MANIFESTUAC:level='highestAvailable' uiAccess='true'");
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) not found; building without the app icon");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let icon =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("icon.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let parts = win32_version_components(&version);
    let commas = parts
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "m7kor"
      VALUE "FileDescription", "Reverse Controller"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Reverse Controller"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "Copyright (c) 2026 Reverse Controller Contributors; PolyForm Noncommercial 1.0.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "\\\\"),
    );
    let rc_file = out_dir.join("app.rc");
    let res_file = out_dir.join("app.res");
    if std::fs::write(&rc_file, script).is_err() {
        println!(
            "cargo:warning=could not write the resource script; building without the app icon"
        );
        return;
    }
    let ok = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", res_file.display());
    } else {
        println!("cargo:warning=rc.exe failed; building without the app icon");
    }
}

// The Windows VERSIONINFO numeric fields must contain only decimal
// components. A Cargo prerelease (e.g. 2.0.4-rc.1) is still a 2.0.4 build,
// not 2.0.0: never parse its patch field as a whole semver identifier.
fn win32_version_components(version: &str) -> [u32; 4] {
    let core = version.split_once('-').map_or(version, |(core, _)| core);
    let mut parts = [0; 4];
    for (out, component) in parts.iter_mut().zip(core.split('.')) {
        *out = component.parse().unwrap_or(0);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prerelease_version_keeps_its_numeric_patch_value() {
        assert_eq!(win32_version_components("2.0.4-rc.1"), [2, 0, 4, 0]);
        assert_eq!(win32_version_components("2.0.3"), [2, 0, 3, 0]);
    }
}

/// The newest x64 `rc.exe` in the Windows 10/11 SDK (or `$RC`).
fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        return Some(PathBuf::from(rc));
    }
    let root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.exists())
        .collect();
    versions.sort();
    versions.pop()
}
