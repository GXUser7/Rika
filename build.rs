use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn parse_sdk_version_key(path: &Path) -> Vec<u64> {
    path.file_name()
        .and_then(|s| s.to_str())
        .map(|name| {
            name.split('.')
                .filter_map(|part| part.parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default()
}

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
    // Prefer newest installed Windows SDK using numeric version segments
    versions.sort_by(|a, b| {
        parse_sdk_version_key(b)
            .cmp(&parse_sdk_version_key(a))
            .then_with(|| b.cmp(a))
    });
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
        let output = Command::new(&rc_bin)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_file)
            .arg("assets/rika.rc")
            .output();

        if let Ok(out) = output
            && out.status.success()
            && res_file.is_file()
        {
            println!("cargo:rustc-link-arg={}", res_file.display());
            return true;
        }
    }
    false
}

fn windres_candidates_for_arch(arch: &str) -> Vec<&'static str> {
    match arch {
        "x86" => vec![
            "i686-w64-mingw32-windres",
            "windres",
            r"C:\msys64\mingw32\bin\windres.exe",
            r"C:\msys64\ucrt64\bin\windres.exe",
        ],
        "aarch64" => vec!["aarch64-w64-mingw32-windres", "windres"],
        _ => vec![
            "windres",
            "x86_64-w64-mingw32-windres",
            r"C:\msys64\ucrt64\bin\windres.exe",
            r"C:\msys64\mingw64\bin\windres.exe",
        ],
    }
}

fn compile_resources_windres(out_dir: &Path, arch: &str, as_res: bool) -> bool {
    let out_file = out_dir.join(if as_res { "rika.res" } else { "rika_res.o" });
    let format_arg = if as_res { "res" } else { "coff" };

    for bin in windres_candidates_for_arch(arch) {
        let mut cmd = Command::new(bin);
        // If invoking windres via absolute path (e.g. C:\msys64\ucrt64\bin\windres.exe),
        // prepend its bin directory to PATH so windres can locate `gcc` for preprocessing.
        if let Some(parent) = Path::new(bin).parent()
            && !parent.as_os_str().is_empty()
            && parent.is_dir()
        {
            let mut paths = vec![parent.to_path_buf()];
            if let Some(existing) = env::var_os("PATH") {
                paths.extend(env::split_paths(&existing));
            }
            if let Ok(joined) = env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }

        cmd.args(["assets/rika.rc", "-O", format_arg]);
        if !as_res {
            match arch {
                "x86" => {
                    cmd.args(["-F", "pe-i386"]);
                }
                "x86_64" => {
                    cmd.args(["-F", "pe-x86-64"]);
                }
                _ => {}
            }
        }
        cmd.arg("-o").arg(&out_file);

        if let Ok(out) = cmd.output()
            && out.status.success()
            && out_file.is_file()
        {
            println!("cargo:rustc-link-arg={}", out_file.display());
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

    // WebView2Loader.dll is embedded inside rika.exe (static lib on MSVC, embedded runtime shim on GNU x64),
    // so no loose DLL needs to be copied next to target/{debug,release}/rika.exe.
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());

    // IMPORTANT: Never pass a raw `.res` file to GNU `ld.exe` (it fails with "file format not recognized").
    // On MSVC, `link.exe`/`lld-link` accepts `.res` directly (including arch-neutral `windres -O res`).
    let embedded = if target_env == "msvc" {
        compile_resources_msvc(&out_dir, &target_arch)
            || compile_resources_windres(&out_dir, &target_arch, true)
    } else {
        compile_resources_windres(&out_dir, &target_arch, false)
    };

    if !embedded {
        let hint = if target_env == "msvc" {
            "neither rc.exe nor windres succeeded"
        } else {
            "windres not found or failed (ensure MinGW/MSYS2 bin is in PATH)"
        };
        println!(
            "cargo:warning=Could not embed assets/rika.rc ({hint}); rika.exe will lack embedded icon/version resources"
        );
    }
}
