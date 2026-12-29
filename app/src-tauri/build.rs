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
            // Expose OUT_DIR so `#[cfg(test)]` in `src/lib.rs` can link `resource` with
            // `+whole-archive` for unit tests without duplicating `.rsrc` on `bin "app"`,
            // and keep `rustc-link-arg-tests` for integration test binaries (`tests/*.rs`).
            println!("cargo:rustc-link-search=native={}", out.display());
            println!("cargo:rustc-link-arg-tests=-Wl,--whole-archive");
            println!("cargo:rustc-link-arg-tests={}", gnu_res.display());
            println!("cargo:rustc-link-arg-tests=-Wl,--no-whole-archive");
        }
    }
}
