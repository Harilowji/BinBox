fn main() {
    tauri_build::build();

    // `tauri_build` only forwards the Windows Common Controls v6 manifest resource
    // via `rustc-link-arg-bins`, so unit test binaries (`cargo test --lib`) miss it
    // and fail to load `TaskDialogIndirect` from `comctl32.dll` at startup.
    if let Ok(out_dir) = std::env::var("OUT_DIR") {
        let out = std::path::Path::new(&out_dir);
        let msvc_res = out.join("resource.lib");
        if msvc_res.exists() {
            println!("cargo:rustc-link-arg-tests={}", msvc_res.display());
        }
        let gnu_res = out.join("libresource.a");
        if gnu_res.exists() {
            // GNU ld drops unreferenced archive members unless wrapped in --whole-archive,
            // which otherwise leaves Windows unit test binaries without the ComCtl v6 manifest.
            println!("cargo:rustc-link-arg-tests=-Wl,--whole-archive");
            println!("cargo:rustc-link-arg-tests={}", gnu_res.display());
            println!("cargo:rustc-link-arg-tests=-Wl,--no-whole-archive");
        }
    }
}
