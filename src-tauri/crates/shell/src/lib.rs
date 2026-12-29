//! The system shell, login and display services, usable without her pages.
//! Her guard and the taskbar probe link the same recovery implementation.
use waku_foundation::lock;
#[cfg(any(windows, target_os = "macos"))]
use waku_foundation::spawn_named;
use waku_settings::data;
use waku_platform::appbar;
#[cfg(windows)]
use waku_platform::{detach, win32};
pub mod shell;
pub mod systray;
pub mod tasks;
pub mod fullscreen;
pub mod paper;
pub mod logon;
#[cfg(target_os = "macos")]
pub mod main_queue;
pub mod pins;
pub mod taskbar;
pub mod shortcuts;
pub mod desk;
pub mod backplate;
