fn main() {
    println!("cargo:rerun-if-env-changed=ZSTD_LIB_DIR");
    if let Ok(dir) = std::env::var("ZSTD_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    } else if cfg!(target_os = "macos") {
        println!("cargo:rustc-link-search=native=/opt/homebrew/lib");
    }
}
