//! Location of shared test inputs, even when a runner copies the compiled
//! tests and fixtures to an isolated machine. Never linked by her desktop.
use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    if let Some(dir) = std::env::var_os("WAKUWAKU_TEST_ROOT") {
        let dir = PathBuf::from(dir);
        assert!(dir.is_absolute(), "WAKUWAKU_TEST_ROOT must be an absolute path");
        dir
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap().to_owned()
    }
}

pub fn fixtures() -> PathBuf {
    root().join("test/fixtures")
}

/// Every crate and her desktop, without vendor, target or Cargo's caches.
pub fn rust_sources() -> Vec<PathBuf> {
    let base = root().join("src-tauri");
    let mut dirs = vec![base.join("src"), base.join("crates")];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|x| x == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}
