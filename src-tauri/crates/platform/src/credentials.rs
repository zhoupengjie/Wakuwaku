//! Passwords by the existing system name. Account naming belongs to the caller.
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{delete_named, read_named, write_named};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{delete_named, read_named, write_named};
#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::{delete_named, read_named, write_named};

#[cfg(windows)]
#[test]
fn a_password_is_kept_and_forgotten() {
    assert_eq!(windows::credential_size(), if cfg!(target_pointer_width = "64") { 80 } else { 52 });
    let id = format!("Wakuwaku mail test-{}", std::process::id());
    write_named(&id, "授权码 x\"y").unwrap();
    assert_eq!(read_named(&id).as_deref(), Some("授权码 x\"y"));
    delete_named(&id);
    assert_eq!(read_named(&id), None);
}
