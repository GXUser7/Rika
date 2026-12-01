use std::env;
use std::path::PathBuf;
use std::process::Command;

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
        {
            println!("cargo:rustc-link-arg={}", res_obj.display());
            break;
        }
    }
}
