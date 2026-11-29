use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe(arch: &str) -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    let subarch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => "x86",
    };

    let kits_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits_root) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for ver in versions {
            let candidate = ver.join(subarch).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let res_path = out_dir.join("app.res");
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());

    if target_env == "msvc" {
        if let Some(rc) = find_rc_exe(&target_arch) {
            let status = Command::new(&rc)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg("assets/app.rc")
                .status();
            if let Ok(s) = status {
                if s.success() {
                    println!("cargo:rustc-link-arg-bins={}", res_path.display());
                    return;
                }
            }
        }
        println!("cargo:warning=rc.exe not found; skipping .exe icon resource");
    } else if target_env == "gnu" {
        let status = Command::new("windres")
            .arg("assets/app.rc")
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&res_path)
            .status();
        if let Ok(s) = status {
            if s.success() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            }
        }
    }
}
