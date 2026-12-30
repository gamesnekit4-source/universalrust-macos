fn main() {
    // rust-embed reads this directory at compile time. Rebuild when Vite changes it.
    println!("cargo:rerun-if-changed=frontend/dist");
}
