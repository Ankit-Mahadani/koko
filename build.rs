use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads");
    println!("cargo:rerun-if-changed=assets/koko.rc");
    println!("cargo:rerun-if-changed=assets/koko.ico");

    let rev = std::env::var("KOKO_BUILD_REV")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| git_output(&["rev-list", "--count", "HEAD"]))
        .unwrap_or_else(|| "1".to_string());

    let sha = std::env::var("GITHUB_SHA")
        .ok()
        .map(|s| s.chars().take(7).collect::<String>())
        .filter(|s| !s.is_empty())
        .or_else(|| git_output(&["rev-parse", "--short", "HEAD"]))
        .unwrap_or_else(|| "local".to_string());

    println!("cargo:rustc-env=KOKO_BUILD_REV={rev}");
    println!("cargo:rustc-env=KOKO_GIT_SHA={sha}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_icon();
    }
}

fn embed_windows_icon() {
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let rc_file = Path::new("assets/koko.rc");
    if !rc_file.exists() {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let obj_path = Path::new(&out_dir).join("koko_res.o");
        for tool in ["windres.exe", "x86_64-w64-mingw32-windres.exe"] {
            let status = Command::new(tool)
                .args(["-O", "coff"])
                .arg(rc_file)
                .arg("-o")
                .arg(&obj_path)
                .status();
            if matches!(status, Ok(s) if s.success()) && obj_path.exists() {
                println!("cargo:rustc-link-arg-bins={}", obj_path.display());
                return;
            }
        }
        println!("cargo:warning=windres not found; skipping EXE icon resource embedding");
        return;
    }

    let res_path = Path::new(&out_dir).join("koko.res");
    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; skipping EXE icon resource embedding");
        return;
    };

    let status = Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(rc_file)
        .status();

    if matches!(status, Ok(s) if s.success()) && res_path.exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(out) = Command::new("rc.exe").arg("/?").output() {
        if out.status.success() || !out.stdout.is_empty() || !out.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut best: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(kits) {
        for entry in entries.flatten() {
            let candidate = entry.path().join("x64").join("rc.exe");
            if candidate.is_file() {
                best = Some(candidate);
            }
        }
    }
    best
}

fn git_output(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
