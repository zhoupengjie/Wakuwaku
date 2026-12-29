use std::path::{Path, PathBuf};

use super::Asked;

pub fn running() -> Option<Option<PathBuf>> {
    None
}

pub fn elsewhere() -> Vec<(&'static str, PathBuf)> {
    Vec::new()
}

pub fn pawnio() -> Option<String> {
    None
}

pub fn desktop_runtimes() -> Vec<u32> {
    Vec::new()
}

pub fn open_folder(_dir: &Path) {}

pub fn elevate(_owner: isize, _file: &Path, _params: &str, _dir: &Path, _wait_ms: Option<u32>) -> Asked {
    Asked::Failed("not on this system".into())
}

pub fn program_files() -> Option<PathBuf> {
    None
}

pub fn make_dir(_dir: &Path, _sddl: &str) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub fn sddl_of(_path: &Path) -> Option<String> {
    None
}
