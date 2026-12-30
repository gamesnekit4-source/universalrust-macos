fn main() {
    // rust-embed reads this directory at compile time. Rebuild when Vite changes it.
    println!("cargo:rerun-if-changed=frontend/dist");
    println!("cargo:rerun-if-changed=assets/icon_res.o");
    println!("cargo:rerun-if-changed=assets/icon_64.rgba");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let res_path = std::path::Path::new(&manifest_dir).join("assets").join("icon_res.o");
        if res_path.exists() {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
    }
}
