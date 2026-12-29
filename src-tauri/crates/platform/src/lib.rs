//! System interactions. Raw window handles stay on this side of the UI boundary.
use waku_foundation::lock;

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub mod app_id;
pub mod jump;
