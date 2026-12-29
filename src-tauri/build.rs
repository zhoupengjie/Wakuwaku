use std::path::PathBuf;

fn main() {
    // The source tree she is built in (data.rs: an exe run from its target
    // folder keeps its data in the tree), unless this is a release asset
    // (scripts/build-release.ps1 sets WAKUWAKU_ASSET=1): one runs only from
    // where it was put, and carries no path of the machine that built it.
    println!("cargo:rerun-if-env-changed=WAKUWAKU_ASSET");
    if std::env::var_os("WAKUWAKU_ASSET").is_none() {
        let tree = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
        println!("cargo:rustc-env=WAKUWAKU_SOURCE_TREE={tree}");
    }
    pages();
    tauri_build::build();
    // The examples that make Tauri windows (examples/embed_spike.rs) linked
    // with her exe's resource too: tauri-build gives it to the bins alone,
    // and without its manifest (Common Controls 6) Windows will not start
    // one (0xC0000139, an entry point of comctl32's not found).
    let resource = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("resource.lib");
    if resource.exists() {
        println!("cargo:rustc-link-arg-examples={}", resource.display());
    }
}

// Her pages as WebView2 runs them: src/ (TypeScript, its pages and styles)
// written into dist/, which tauri.conf.json's frontendDist points at and the
// exe carries, by scripts/build-pages.mjs with Node (22.13 or later; no npm
// packages needed). Run again whenever anything in src/ changes, so every
// build carries the pages as they are. NODE names another node than the one
// on PATH.
fn pages() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let root = manifest.join("..");
    let script = root.join("scripts").join("build-pages.mjs");
    println!("cargo:rerun-if-changed={}", root.join("src").display());
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rerun-if-env-changed=NODE");
    let node = std::env::var_os("NODE").unwrap_or_else(|| "node".into());
    let out = std::process::Command::new(&node)
        .arg(&script)
        .current_dir(&root)
        .output()
        .unwrap_or_else(|e| panic!("her pages are built with Node (scripts/build-pages.mjs, Node 22.13 or later), and {node:?} would not start: {e}"));
    if !out.status.success() {
        panic!("scripts/build-pages.mjs:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}
