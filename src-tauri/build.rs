fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/flash_capture.c");
    cc::Build::new()
        .file("src/flash_capture.c")
        .warnings(false)
        .compile("pm3studio_flash_capture");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rerun-if-changed=src/clipboard_ios.m");
        cc::Build::new().file("src/clipboard_ios.m").flag("-fobjc-arc").compile("studio_clipboard");
    }
    // Android 15+ devices can use 16 KB memory pages; align the ELF LOAD
    // segments so the native library still loads there.
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("android") {
        println!("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384");
    }
    println!("cargo:rerun-if-env-changed=PM3_CLIENT_COMMIT");
    let commit = std::env::var("PM3_CLIENT_COMMIT")
        .unwrap_or_else(|_| "e28401f24736427abc4f6e32f008136ef4fb236f".to_string());
    println!("cargo:rustc-env=PM3_CLIENT_COMMIT={commit}");
    tauri_build::build()
}
