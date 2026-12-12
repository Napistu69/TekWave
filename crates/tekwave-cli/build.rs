//! Build script: lists every crate linked into this build, so "tekwave diagnose" can prove
//! no network, telemetry or ASIO crate is compiled in.
include!("../../src-tauri/linked_names.rs");

fn main() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("linked-crates.txt");
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("Cargo.toml");
    let target = std::env::var("TARGET").unwrap();
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../../src-tauri/linked_names.rs");
    let names = build_linked_names(&manifest, &target, "tekwave-cli");
    std::fs::write(out, names.join("\n")).unwrap();
}
