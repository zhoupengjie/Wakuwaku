// Desktop host, created once during setup and kept in Tauri's state.
// The runtime owns settings, sessions and approval queues. Only the host
// knows how to update windows, menus and desktop services in response.
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use waku_foundation::{now_ms, spawn_named};

use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

#[cfg(windows)]
use crate::frameless;
use crate::lock::Lock;
#[cfg(feature = "mail")]
use crate::mail;
use crate::{backplate, bars, crash, data, desk, focus, fullscreen, i18n, island, logon, notify, pet, plugins, power, screen, settings, shortcuts, taskbar, tray, wallpaper, widgets};
use crate::agents::{asks, connection, state};
use waku_runtime::{PageEvent, Snapshot};
use crate::config;

mod events;
mod idle;
mod lifecycle;
mod pages;
mod preferences;
mod visibility;
mod windows;

pub use visibility::{absorb, come_home, set_display, set_out};

// Her port, unless WAKUWAKU_PORT says another (a test's copy, mostly): the
// agents' hub's (agent-hub PORT), where its other apps find it.
pub const DEFAULT_PORT: u16 = agent_hub::PORT;

// What every part shares. No two of its locks are ever held at once: each
// a Lock (lock.rs), which says so should a thread take one holding another.
pub struct Shared {
    pub app: AppHandle,
    pub dir: PathBuf,
    pub port: u16,
    pub services: waku_app::Services,
    pub win: Lock<pet::Win>,
    pub island: Lock<island::Island>,
    screens: Lock<screen::Screens>,
    // Out of sight: hidden from the tray, or another app is full screen.
    pub hidden: AtomicBool,
    by_fullscreen: AtomicBool,
    // Nobody at the keyboard or mouse for a while (check_quiet).
    quiet: AtomicBool,
    greeted: AtomicBool,
    is_logging: bool,
    // Our windows' handles: never counted as another app full screen.
    own: Lock<Vec<isize>>,
    // The window that had the keyboard before one of hers took it.
    prev_focus: Lock<isize>,
    push_pending: AtomicBool,
    // Until when (ms) a loss of focus is our own doing: showing a window of
    // hers makes it the active one, and that is no click elsewhere.
    pub shuffle_until: std::sync::atomic::AtomicU64,
    // Debug only: answers to /debug/eval, by id.
    pub evals: Lock<(u64, std::collections::HashMap<u64, std::sync::mpsc::Sender<Value>>)>,
}

impl Shared {
    // Made once, as she starts (desktop.rs setup), and kept in Tauri's state.
    // Two of its locks held at once are said in her log (lock.rs: a debug
    // build's only).
    pub fn new(app: AppHandle, dir: PathBuf, port: u16, services: waku_app::Services) -> Arc<Self> {
        let is_logging = dir.join("debug.on").exists();
        let screens = Lock::new("screens", screen::read(&app));
        let sh = Arc::new(Shared {
            app,
            is_logging,
            dir,
            port,
            services,
            win: Lock::new("win", pet::Win::default()),
            island: Lock::new("island", island::Island::default()),
            screens,
            hidden: AtomicBool::new(false),
            by_fullscreen: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            greeted: AtomicBool::new(false),
            own: Lock::new("own", Vec::new()),
            prev_focus: Lock::new("prev_focus", 0),
            push_pending: AtomicBool::new(false),
            shuffle_until: std::sync::atomic::AtomicU64::new(0),
            evals: Lock::new("evals", (0, std::collections::HashMap::new())),
        });
        let said = Arc::downgrade(&sh);
        crate::lock::say_with(move |line| {
            if let Some(sh) = said.upgrade() {
                sh.log(line);
            }
        });
        sh
    }
}

pub(crate) fn shared(app: &AppHandle) -> Arc<Shared> {
    app.state::<Arc<Shared>>().inner().clone()
}
