//! Her global shortcuts, registered by the Windows message pump or by Carbon
//! on the Mac's main thread. Her pages decide how to handle a press.
use std::sync::Arc;

use crate::lock::Lock;
#[cfg(any(windows, target_os = "macos"))]
use waku_desktop::shortcuts::parse_shortcut;
use waku_settings::config::Config;

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Shortcut {
    Approve,
    Deny,
    Island,
}

pub trait Host: Send + Sync + 'static {
    fn log(&self, line: &str);
    fn config(&self) -> Arc<Config>;
    fn settings_open(&self) -> bool;
    fn is_fullscreen(&self) -> bool;
    fn pressed(&self, key: Shortcut);
    fn status(&self, failed: &[String]);
    #[cfg(windows)]
    fn push_settings(&self);
    #[cfg(target_os = "macos")]
    fn on_main(&self, f: fn());
}

static FAILED: Lock<Vec<String>> = Lock::new("shortcuts::FAILED", Vec::new());

pub fn failed() -> Vec<String> {
    FAILED.lock().unwrap().clone()
}

#[cfg(any(windows, target_os = "macos"))]
fn set_failed(list: Vec<String>) {
    *FAILED.lock().unwrap() = list;
}

#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
mod mac;

pub fn start(sh: &Arc<impl Host>) {
    #[cfg(windows)]
    win::start_worker(sh.clone());
    #[cfg(target_os = "macos")]
    mac::start(sh.clone());
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = sh;
}

pub fn update() {
    #[cfg(windows)]
    win::notify_reload();
    #[cfg(target_os = "macos")]
    mac::reload();
}

// The settings recording a shortcut (on), or done with it (off).
pub fn pause(on: bool) {
    #[cfg(windows)]
    win::pause(on);
    #[cfg(target_os = "macos")]
    mac::pause(on);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = on;
}
