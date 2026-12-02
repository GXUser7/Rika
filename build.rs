use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_windows_sdk_rc(arch: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let sdk_arch = match arch {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => "x64",
    };

    if let Ok(sdk_dir) = env::var("WindowsSdkDir") {
        let base = PathBuf::from(sdk_dir).join("bin");
        collect_rc_in_sdk_bin(&base, sdk_arch, &mut out);
    }

    for root in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        collect_rc_in_sdk_bin(Path::new(root), sdk_arch, &mut out);
    }

    out.push(PathBuf::from("rc.exe"));
    out.push(PathBuf::from("rc"));
    out.push(PathBuf::from("llvm-rc"));
    out
}

fn collect_rc_in_sdk_bin(bin_root: &Path, sdk_arch: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(bin_root) else {
        return;
    };
    let mut versions: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse(); // Prefer newest installed Windows SDK
    for ver in versions {
        let cand = ver.join(sdk_arch).join("rc.exe");
        if cand.is_file() && !out.contains(&cand) {
            out.push(cand);
        }
    }
    let direct = bin_root.join(sdk_arch).join("rc.exe");
    if direct.is_file() && !out.contains(&direct) {
        out.push(direct);
    }
}

fn compile_resources_msvc(out_dir: &Path, arch: &str) -> bool {
    let res_file = out_dir.join("rika.res");
    for rc_bin in find_windows_sdk_rc(arch) {
        let status = Command::new(&rc_bin)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_file)
            .arg("assets/rika.rc")
            .status();

        if let Ok(s) = status
            && s.success()
            && res_file.is_file()
        {
            println!("cargo:rustc-link-arg={}", res_file.display());
            return true;
        }
    }
    false
}

fn compile_resources_gnu(out_dir: &Path) -> bool {
    let res_obj = out_dir.join("rika_res.o");
    let windres_candidates = [
        "windres",
        "x86_64-w64-mingw32-windres",
        r"C:\msys64\ucrt64\bin\windres.exe",
    ];

    for bin in windres_candidates {
        let status = Command::new(bin)
            .args(["assets/rika.rc", "-O", "coff", "-o"])
            .arg(&res_obj)
            .status();

        if let Ok(s) = status
            && s.success()
            && res_obj.is_file()
        {
            println!("cargo:rustc-link-arg={}", res_obj.display());
            return true;
        }
    }
    false
}

fn main() {
    println!("cargo:rerun-if-changed=assets/rika.ico");
    println!("cargo:rerun-if-changed=assets/rika.rc");
    println!("cargo:rerun-if-changed=assets/WebView2Loader.dll");

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    // Copy WebView2Loader.dll next to the compiled target/{debug,release}/rika.exe
    if let Some(target_profile_dir) = out_dir.ancestors().nth(3) {
        let src_dll = PathBuf::from("assets/WebView2Loader.dll");
        if src_dll.exists() {
            let _ = std::fs::copy(&src_dll, target_profile_dir.join("WebView2Loader.dll"));
        }
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());

    let embedded = if target_env == "msvc" {
        compile_resources_msvc(&out_dir, &target_arch) || compile_resources_gnu(&out_dir)
    } else {
        compile_resources_gnu(&out_dir) || compile_resources_msvc(&out_dir, &target_arch)
    };

    if !embedded {
        println!(
            "cargo:warning=Could not embed assets/rika.rc (neither rc.exe nor windres succeeded); rika.exe will lack embedded icon/version resources"
        );
    }
}
