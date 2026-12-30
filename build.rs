use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where.exe").arg("rc.exe").output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                let pb = PathBuf::from(line);
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
    }

    let pf86 = env::var_os("ProgramFiles(x86)")?;
    let sdk_bin = PathBuf::from(pf86)
        .join("Windows Kits")
        .join("10")
        .join("bin");
    let mut candidates: Vec<PathBuf> = fs::read_dir(&sdk_bin)
        .ok()?
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-env-changed=CODEVOICE_SKIP_UAC_MANIFEST");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let assets_dir = manifest_dir.join("assets");
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

        let rc_exe = find_rc_exe().expect("Windows SDK rc.exe not found");
        let out_res = out_dir.join("app.res");
        let status = Command::new(&rc_exe)
            .current_dir(&assets_dir)
            .arg("/nologo")
            .arg(format!("/fo{}", out_res.display()))
            .arg("app.rc")
            .status()
            .expect("failed to execute rc.exe");
        assert!(status.success(), "rc.exe failed with status: {status}");
        println!(
            "cargo:rustc-link-arg-bin=code-voice-input={}",
            out_res.display()
        );

        if env::var("CODEVOICE_SKIP_UAC_MANIFEST").as_deref() != Ok("1") {
            let manifest_path = assets_dir.join("app.manifest");
            println!("cargo:rustc-link-arg-bin=code-voice-input=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg-bin=code-voice-input=/MANIFESTUAC:NO");
            println!(
                "cargo:rustc-link-arg-bin=code-voice-input=/MANIFESTINPUT:{}",
                manifest_path.display()
            );
        }
    }
}
