//! Her Windows taskbar. The message loop, hooks and recovery run without a
//! WebView dependency. The desktop owns the windows and page routing.
#![cfg(windows)]

use std::path::Path;
use std::sync::Arc;
use serde_json::Value;
use waku_foundation::{lock, spawn_named, Chain};
use waku_platform::{appbar, audio, icons, inputs, power, wallpaper, win32};
use waku_settings::{config::Config, data};
use waku_shell::{fullscreen, shell, systray, taskbar, tasks};
use waku_i18n as i18n;

pub mod embed;
pub mod win;
mod winkeys;
pub use winkeys::pause;

pub type Bounds = (i32, i32, i32, i32);
pub type Target = (String, String, Chain, Vec<String>);

// A fresh page takes what she sent last without refreshing the other
// displays. Borrowed values never cross a thread boundary here.
pub enum Event<'a> {
    Windows(&'a Value, Delivery),
    Keys(&'a Value, Delivery),
    Wallpaper(&'a Value),
    Look(&'a Value),
    ImeIcons(Value),
    Tray(&'a Value),
    Press(i32, i32),
    Start(bool),
    Focus(Value),
}

#[derive(Eq, PartialEq)]
pub enum Delivery {
    Update,
    Replay,
}

pub trait Host: Send + Sync + 'static {
    fn retain(&self) -> Arc<dyn Host>;
    fn dir(&self) -> &Path;
    fn config(&self) -> Arc<Config>;
    fn set_pins(&self, pins: Vec<Value>);
    fn log(&self, line: &str);
    fn is_quiet(&self) -> bool;
    fn jump_targets(&self) -> Vec<Target>;
    fn displays(&self) -> Vec<Bounds>;
    fn own_windows(&self) -> Vec<isize>;
    fn island_hwnd(&self) -> isize;
    fn scale(&self) -> f64;
    fn shown(&self) -> bool;
    fn keyboard(&self, on: bool) -> bool;
    fn main_windows(&self, all: &Value) -> Value;
    fn on_main(&self, work: fn());
    fn allow_wallpaper(&self, file: &Path);
    fn read_papers(&self);
    fn reclaim_bar(&self) -> Option<Bounds>;
    fn take_strip_again(&self);
    fn keep_work(&self, eager: bool);
    fn apply_visibility(&self);
    fn give_up(&self);
    fn publish(&self, event: Event<'_>);
}
