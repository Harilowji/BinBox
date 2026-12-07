fn main() {
    tauri_build::build();

    // `tauri_build` only forwards the Windows Common Controls v6 manifest resource
    // via `rustc-link-arg-bins`, so unit test binaries (`cargo test --lib`) miss it
    // and fail to load `TaskDialogIndirect` from `comctl32.dll` at startup.
    if let Ok(out_dir) = std::env::var("OUT_DIR") {
        let out = std::path::Path::new(&out_dir);
        for candidate in ["resource.lib", "libresource.a"] {
            let res_path = out.join(candidate);
            if res_path.exists() {
                println!("cargo:rustc-link-arg-tests={}", res_path.display());
            }
        }
    }
}
