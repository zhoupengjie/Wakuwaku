//! Optional Windows preview. The Tauri loop still owns the tray, hooks and
//! HTTP service. Neither renderer is allowed to take the shell on its own.
mod controller;
mod mailbox;
mod power;
mod press;
mod scene;
mod worker;

use crate::{appbar::Edge, island, Shared};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use waku_desktop::hybrid::{Command, Event};

enum Message {
    Wake,
    Open,
    Pressed(i32, i32),
    Response(u64, Event),
    Lost(u64),
    Output(Option<waku_desktop::hybrid::Adapter>),
}

struct Bridge {
    tx: SyncSender<Message>,
    keys: mailbox::Outbox,
    running: AtomicBool,
    dirty: AtomicBool,
    power_changed: AtomicBool,
    shell_changed: AtomicBool,
    tray: Mutex<Value>,
    settings: Mutex<Option<String>>,
    handles: [AtomicIsize; 2],
    stopped: Mutex<mpsc::Receiver<()>>,
}

impl Bridge {
    fn key(&self, key: Command) -> bool {
        // Her hook cannot wait for a pipe or an Explorer call. A full wake
        // channel is already sufficient to make the controller drain keys.
        if !self.keys.send(key) {
            return false;
        }
        let _ = self.tx.try_send(Message::Wake);
        true
    }
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

fn active_bridge() -> Option<&'static Bridge> {
    BRIDGE.get().filter(|b| b.running.load(Ordering::Acquire))
}

pub fn active() -> bool {
    active_bridge().is_some()
}

pub fn surface() -> Option<(&'static str, bool)> {
    active_bridge().map(|b| {
        let ready = b.handles[0].load(Ordering::Acquire) != 0;
        let expanded = b.handles[1].load(Ordering::Acquire) != 0;
        (if expanded { "cpui+gpui" } else { "cpui" }, ready)
    })
}

fn supported(sh: &Shared) -> bool {
    !sh.config().out
        && !island::is_split(sh)
        // Explorer hides every strip as one. Never leave a requested secondary
        // strip missing while only one native resident is available.
        && !(crate::bars::wanted(sh) && sh.screens().areas.len() > 1)
        && (sh.home() != "taskbar" || island::edge(sh) == Edge::Bottom)
}

fn location() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("ui"))
}

pub fn requested(sh: &Shared) -> bool {
    // Her native workers cannot reproduce every pet, material and panel yet.
    // Check the explicit preview request *before* looking at her layout.
    if !waku_desktop::hybrid::native_preview_requested(std::env::args_os().skip(1)) {
        return false;
    }
    if !supported(sh) {
        sh.log(
            "native UI: desktop pet, dock or non-bottom strip requested, keeping the classic UI",
        );
        return false;
    }
    if !location().is_some_and(|p| p.join("waku-resident.exe").is_file()) {
        sh.log("native UI: resident unavailable, keeping the classic UI");
        return false;
    }
    true
}

pub fn start(sh: &Arc<Shared>) -> std::io::Result<()> {
    let base = location().ok_or(std::io::ErrorKind::NotFound)?;
    let (tx, rx) = mpsc::sync_channel(64);
    let (done, stopped) = mpsc::sync_channel(1);
    let bridge = Bridge {
        tx,
        keys: mailbox::Outbox::default(),
        running: AtomicBool::new(true),
        dirty: AtomicBool::new(true),
        power_changed: AtomicBool::new(true),
        shell_changed: AtomicBool::new(true),
        tray: Mutex::new(Value::Null),
        settings: Mutex::new(None),
        handles: Default::default(),
        stopped: Mutex::new(stopped),
    };
    BRIDGE
        .set(bridge)
        .map_err(|_| std::io::ErrorKind::AlreadyExists)?;
    let sh = sh.clone();
    std::thread::Builder::new()
        .name("native surfaces".into())
        .spawn(move || {
            let b = BRIDGE.get().expect("registered UI");
            let exit = controller::Controller::new(&sh, b, base).run(rx);
            let _ = done.send(());
            if b.running.swap(false, Ordering::AcqRel) {
                // One-way recovery, on the same runtime. No second hook server
                // or new session store. Pages are created only when needed.
                // Building a WebView from a synchronous main-thread callback
                // can deadlock WebView2. Its builder dispatches to Tauri itself.
                crate::desktop::resume_classic(&sh, exit);
            }
        })?;
    Ok(())
}

pub fn shutdown() {
    if let Some(b) = active_bridge() {
        if b.running.swap(false, Ordering::AcqRel) {
            let _ = b.tx.try_send(Message::Wake);
            let _ = b
                .stopped
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3));
        }
    }
}

pub fn refresh() -> bool {
    let Some(b) = active_bridge() else {
        return false;
    };
    if !b.dirty.swap(true, Ordering::AcqRel) {
        let _ = b.tx.try_send(Message::Wake);
    }
    true
}

fn supply_changed() {
    if let Some(b) = active_bridge() {
        b.power_changed.store(true, Ordering::Release);
        refresh();
    }
}

pub fn settings(tab: Option<&str>) -> bool {
    let Some(b) = active_bridge() else {
        return false;
    };
    *b.settings.lock().unwrap() = Some(tab.unwrap_or_default().to_owned());
    refresh()
}

pub fn show() -> bool {
    let Some(b) = active_bridge() else {
        return false;
    };
    let _ = b.tx.try_send(Message::Open);
    true
}

pub fn own_windows(windows: &mut Vec<isize>) {
    if let Some(b) = active_bridge() {
        windows.extend(
            b.handles
                .iter()
                .map(|h| h.load(Ordering::Acquire))
                .filter(|h| *h != 0),
        );
    }
}

pub fn keyboard(enabled: bool) -> bool {
    active_bridge().is_some_and(|b| b.key(Command::Keyboard(enabled)))
}

// The native strip exposes individual windows, even for a group. Win+number
// and her visible buttons must agree on which entry occupies each slot.
pub fn buttons(sh: &Shared, all: &Value) -> Value {
    let main = crate::bars::for_main(sh, all);
    scene::ordered_buttons(&main, &sh.config().taskbar_order)
}

pub fn shell_event(event: &waku_taskbar::Event<'_>) -> bool {
    use waku_taskbar::Event;
    let Some(b) = active_bridge() else {
        return false;
    };
    match event {
        Event::Focus(focus) => {
            let msg = match focus["part"].as_str() {
                Some(part @ ("apps" | "tray")) => Command::Focus {
                    tray: part == "tray",
                    back: focus["back"] == true,
                },
                _ => Command::Keyboard(false),
            };
            b.key(msg);
            return true;
        }
        Event::Tray(list) => {
            // A tray update leaves unchanged PNGs out. Carry them forward
            // only by the same live key, never by the position of an icon.
            let mut guard = b.tray.lock().unwrap();
            let mut updated = (*list).clone();
            if let Some(items) = updated.as_array_mut() {
                for item in items.iter_mut().filter(|v| v.get("png").is_none()) {
                    if let Some(old) = guard
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|v| v["key"] == item["key"])
                    {
                        item["png"] = old["png"].clone();
                    }
                }
            }
            *guard = updated;
        }
        Event::Windows(..) | Event::Look(..) => (),
        _ => return true,
    }
    b.shell_changed.store(true, Ordering::Release);
    refresh();
    true
}
