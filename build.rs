//! Embeds the icons, the manifest (modern controls, DPI) and the file properties into snaptap.exe.

use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    let var = |name: &str| env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    let out = Path::new(&var("OUT_DIR")).join("snaptap.res.o");
    let windres = if cfg!(windows) {
        "windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };
    let version = ["MAJOR", "MINOR", "PATCH"]
        .map(|part| format!("-DV_{part}={}", var(&format!("CARGO_PKG_VERSION_{part}"))));
    let ok = Command::new(windres)
        .args(version)
        .args(["assets/snaptap.rc", "-O", "coff", "-o"])
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "{windres} failed: install mingw-w64 (GNU toolchain)");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
