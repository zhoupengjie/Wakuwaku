//! System interactions. Raw window handles stay on this side of the UI boundary.
use waku_foundation::lock;

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub mod app_id;
pub mod jump;
pub mod credentials;
pub mod appbar;
pub mod audio;
pub mod clock;
pub mod detach;
pub mod focus;
#[cfg(windows)]
pub mod frameless;
pub mod icons;
pub mod inputs;
pub mod notify;
pub mod power;
pub mod pri;
pub mod scripts;
pub mod theme;
pub mod wallpaper;
pub mod scheduler;
pub mod calendar;
pub mod mouse;
#[cfg(target_os = "macos")]
pub mod notch;
