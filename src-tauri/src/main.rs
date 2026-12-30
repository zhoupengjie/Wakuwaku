//! Wakuwaku's desktop host. Her services and native workers are in crates/.
//! launch picks her process role. Only the desktop starts Tauri.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The settings' snapshot (settings.rs) is one json! with every agent's part
// in it: past the default 128 it no longer expands.
#![recursion_limit = "256"]

mod addons;
mod agents;
mod backplate;
mod bars;
mod commands;
mod crash;
mod desk;
mod desktop;
mod embed;
#[cfg(all(windows, feature = "hybrid"))]
mod hybrid;
mod island;
mod launch;
mod lhm_setup;
mod main_wait;
mod loops;
#[cfg(feature = "mail")]
mod mail;
mod market;
mod notch;
mod packs;
mod pet;
mod pins;
mod plugins;
mod screen;
mod server;
mod settings;
mod shared;
mod shortcuts;
mod taskbar;
mod tray;
mod webview;

pub use shared::Shared;
pub(crate) use shared::shared;
pub use waku_foundation::{now_ms, spawn_named};
use waku_foundation::lock;
use waku_assets::fetch;
use waku_desktop::pointer;
use waku_i18n as i18n;
use waku_maintenance::{starts, updates};
use waku_monitor::{gpu, hw, lhm, sensors};
use waku_network::proxy;
use waku_platform::{appbar, clock, detach, focus, icons, inputs, notify, power, pri, theme, wallpaper};
#[cfg(windows)]
use waku_platform::{frameless, win32};
use waku_settings::{config, data};
use waku_shell::{fullscreen, logon, paper, shell, systray, tasks};
use waku_widgets as widgets;

fn main() {
    launch::run(desktop::run);
}
