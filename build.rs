use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("gamemode_res.o");
    // windres берётся из WINDRES, затем из PATH (MinGW-w64), с запасным локальным путём.
    let local = Path::new(r"F:\Tools\Engines\CppTools\bin\windres.exe");
    let windres = if let Ok(p) = env::var("WINDRES") {
        p
    } else if local.exists() {
        local.to_string_lossy().into_owned()
    } else {
        "windres".to_string()
    };
    let status = Command::new(windres)
        .args(["-O", "coff", "-i", "gamemode.rc", "-o"])
        .arg(&out)
        .status()
        .expect("windres failed");
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg={}", out.display());
    println!("cargo:rerun-if-changed=gamemode.ico");
    println!("cargo:rerun-if-changed=gamemode.rc");
    println!("cargo:rerun-if-changed=gamemode.manifest");
}
