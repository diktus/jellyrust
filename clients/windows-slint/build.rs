fn main() {
    slint_build::compile("ui/app.slint").expect("Failed to compile Slint UI files");

    // Embed Windows application icon (.ico) directly into the PE .exe resource
    // on both native Windows MSVC/GNU builds and Linux->Windows MinGW cross-builds.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        println!("cargo:rerun-if-changed=assets/app.rc");
        println!("cargo:rerun-if-changed=assets/jellyrust.ico");

        let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let res_obj = out_dir.join("jellyrust_icon.o");
        let windres_candidates = ["x86_64-w64-mingw32-windres", "windres"];

        for bin in windres_candidates {
            if let Ok(status) = std::process::Command::new(bin)
                .args([
                    "-I",
                    "assets",
                    "-i",
                    "assets/app.rc",
                    "-o",
                    res_obj.to_str().unwrap(),
                    "-O",
                    "coff",
                ])
                .status()
            {
                if status.success() {
                    println!("cargo:rustc-link-arg={}", res_obj.display());
                    break;
                }
            }
        }
    }
}
