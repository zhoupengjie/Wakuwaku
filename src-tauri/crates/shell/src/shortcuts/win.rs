use super::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use std::ptr::null_mut;
use crate::win32::{Msg, GetCurrentThreadId, GetLastError, GetMessageW, PostThreadMessageW};

const WM_HOTKEY: u32 = 0x0312;
const WM_USER_RELOAD: u32 = 0x0400 + 101;

const HOTKEY_APPROVE: i32 = 1;
const HOTKEY_DENY: i32 = 2;
const HOTKEY_ISLAND: i32 = 3;

extern "system" {
    fn RegisterHotKey(hwnd: *mut std::ffi::c_void, id: i32, fs_modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(hwnd: *mut std::ffi::c_void, id: i32) -> i32;
}

static THREAD_ID: AtomicU32 = AtomicU32::new(0);
// A shortcut being recorded in the open settings: the keys are let go
// meanwhile, so the combination pressed reaches the settings instead of
// answering a prompt or folding the island.
static PAUSED: AtomicBool = AtomicBool::new(false);

pub fn pause(on: bool) {
    if PAUSED.swap(on, Ordering::SeqCst) != on {
        notify_reload();
    }
}

pub fn start_worker(sh: Arc<dyn Host>) {
    if THREAD_ID.load(Ordering::SeqCst) != 0 {
        return;
    }
    let sh_worker = sh;
    crate::spawn_named("shortcuts", move || {
        let tid = unsafe { GetCurrentThreadId() };
        THREAD_ID.store(tid, Ordering::SeqCst);

        // The failed ones; None while recording (the last say stays shown).
        let register_all = |sh: &dyn Host| -> Option<Vec<String>> {
            unsafe {
                UnregisterHotKey(null_mut(), HOTKEY_APPROVE);
                UnregisterHotKey(null_mut(), HOTKEY_DENY);
                UnregisterHotKey(null_mut(), HOTKEY_ISLAND);
            }
            // Only while the settings are open: closed, the keys are back
            // whatever their page last said.
            if PAUSED.load(Ordering::SeqCst) && sh.settings_open() {
                return None;
            }
            // Yield hotkeys when shortcuts disabled, DND on, or an app is fullscreen
            let cfg = sh.config();
            if !cfg.shortcuts_enabled || cfg.dnd || sh.is_fullscreen() {
                return Some(Vec::new());
            }

            let approve = cfg.shortcut_approve.as_deref().unwrap_or("Alt+Y").to_string();
            let deny = cfg.shortcut_deny.as_deref().unwrap_or("Alt+N").to_string();
            let island = cfg.shortcut_island.as_deref().unwrap_or("Alt+W").to_string();

            let mut failed = Vec::new();

            let list = [
                (HOTKEY_APPROVE, "shortcutApprove", &approve),
                (HOTKEY_DENY, "shortcutDeny", &deny),
                (HOTKEY_ISLAND, "shortcutIsland", &island),
            ];

            for (id, name, spec) in list {
                if spec.trim().is_empty() {
                    continue;
                }
                if let Some((m, vk)) = parse_shortcut(spec) {
                    let res = unsafe { RegisterHotKey(null_mut(), id, m, vk) };
                    if res == 0 {
                        let err = unsafe { GetLastError() };
                        sh.log(&format!("shortcut {name} ({spec}) register failed: {err}"));
                        failed.push(name.to_string());
                    }
                } else {
                    failed.push(name.to_string());
                }
            }
            Some(failed)
        };

        let mut last_failed = register_all(sh_worker.as_ref()).unwrap_or_default();
        set_failed(last_failed.clone());
        sh_worker.status(&last_failed);

        // Retry worker: in case an older running instance is still exiting during update
        if !last_failed.is_empty() {
            retry_registration();
        }

        let mut msg: Msg = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            match msg.message {
                WM_HOTKEY => {
                    let id = msg.wparam as i32;
                    let which = match id {
                        HOTKEY_APPROVE => Shortcut::Approve,
                        HOTKEY_DENY => Shortcut::Deny,
                        HOTKEY_ISLAND => Shortcut::Island,
                        _ => continue,
                    };
                    sh_worker.pressed(which);
                }
                WM_USER_RELOAD => {
                    let Some(failed) = register_all(sh_worker.as_ref()) else { continue };
                    let changed = failed != last_failed;
                    last_failed = failed.clone();
                    set_failed(failed.clone());
                    sh_worker.status(&failed);
                    if changed {
                        sh_worker.push_settings();
                    }
                }
                _ => {}
            }
        }
        THREAD_ID.store(0, Ordering::SeqCst);
    });
}

pub fn notify_reload() {
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe { PostThreadMessageW(tid, WM_USER_RELOAD, 0, 0) };
    }
}

// When upgrading, the new instance starts before the old exits, which
// takes up to 8 s (Shared::quit) and longer while it waits on the
// taskbar's handover. If registration failed initially, retry each
// second for 30 s to reacquire hotkeys.
pub fn retry_registration() {
    crate::spawn_named("shortcuts retry", move || {
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(1000));
            if failed().is_empty() {
                break;
            }
            notify_reload();
        }
    });
}
