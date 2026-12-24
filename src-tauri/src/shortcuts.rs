// Global shortcuts for quick approval / denial and island toggle (zhoupengjie/Wakuwaku)
//
// Listens for global hotkeys via Windows RegisterHotKey in a dedicated message-pump
// thread and informs the island (island:hotkey), allowing the island's own state
// machine to decide whether to answer or expand safely.
use std::sync::{Arc};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use serde_json::json;
#[cfg(windows)]
use tauri::Emitter;

use crate::Shared;
use crate::lock::Lock;

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

static FAILED: Lock<Vec<String>> = Lock::new("shortcuts::FAILED", Vec::new());

pub fn failed() -> Vec<String> {
    FAILED.lock().unwrap().clone()
}

#[cfg(any(windows, target_os = "macos"))]
fn set_failed(list: Vec<String>) {
    *FAILED.lock().unwrap() = list;
}

// Parses shortcut string like "Alt+Y", "Ctrl+Shift+F5".
// Requirements:
// - Must include Ctrl or Alt modifier (Shift alone is rejected).
// - Win modifier is rejected (Windows reserves Win+W, Win+N, etc.).
// - Must have a single valid main key.
pub fn parse_shortcut(s: &str) -> Option<(u32, u32)> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut mods = MOD_NOREPEAT;
    let mut has_primary_mod = false;
    let mut key_part = None;

    for &p in &parts {
        if p.eq_ignore_ascii_case("alt") {
            mods |= MOD_ALT;
            has_primary_mod = true;
        } else if p.eq_ignore_ascii_case("ctrl") || p.eq_ignore_ascii_case("control") {
            mods |= MOD_CONTROL;
            has_primary_mod = true;
        } else if p.eq_ignore_ascii_case("shift") {
            mods |= MOD_SHIFT;
        } else if p.eq_ignore_ascii_case("win") || p.eq_ignore_ascii_case("meta") || p.eq_ignore_ascii_case("super") {
            // Win combinations are rejected for RegisterHotKey
            return None;
        } else if key_part.is_none() {
            key_part = Some(p);
        } else {
            // Multiple non-modifier keys is invalid
            return None;
        }
    }

    // Must contain at least Ctrl or Alt
    if !has_primary_mod {
        return None;
    }

    let key = key_part?;
    let vk = match key {
        k if k.len() == 1 => {
            let c = k.chars().next()?.to_ascii_uppercase();
            if c.is_ascii_alphanumeric() {
                c as u32
            } else {
                return None;
            }
        }
        k if k.eq_ignore_ascii_case("enter") || k.eq_ignore_ascii_case("return") => 0x0D,
        k if k.eq_ignore_ascii_case("space") => 0x20,
        k if k.eq_ignore_ascii_case("tab") => 0x09,
        k if k.eq_ignore_ascii_case("esc") || k.eq_ignore_ascii_case("escape") => 0x1B,
        k if k.len() >= 2 && (k.starts_with('f') || k.starts_with('F')) => {
            let num: u32 = k[1..].parse().ok()?;
            if (1..=12).contains(&num) {
                0x70 + num - 1
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some((mods, vk))
}

// Check duplicate shortcuts
pub fn has_duplicates(keys: &[&str]) -> bool {
    let non_empty: Vec<&str> = keys.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    for (i, &left) in non_empty.iter().enumerate() {
        for &right in &non_empty[(i + 1)..] {
            if left.eq_ignore_ascii_case(right) || parse_shortcut(left).is_some_and(|a| parse_shortcut(right) == Some(a)) {
                return true;
            }
        }
    }
    false
}

#[cfg(windows)]
mod win {
    use super::*;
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

    pub fn start_worker(sh: Arc<Shared>) {
        if THREAD_ID.load(Ordering::SeqCst) != 0 {
            return;
        }
        let sh_worker = sh.clone();
        crate::spawn_named("shortcuts", move || {
            let tid = unsafe { GetCurrentThreadId() };
            THREAD_ID.store(tid, Ordering::SeqCst);

            // The failed ones; None while recording (the last say stays shown).
            let register_all = |sh: &Shared| -> Option<Vec<String>> {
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
                if !sh.config().shortcuts_enabled || sh.config().dnd || sh.is_fullscreen() {
                    return Some(Vec::new());
                }

                let approve = sh.config().shortcut_approve.as_deref().unwrap_or("Alt+Y").to_string();
                let deny = sh.config().shortcut_deny.as_deref().unwrap_or("Alt+N").to_string();
                let island = sh.config().shortcut_island.as_deref().unwrap_or("Alt+W").to_string();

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

            let mut last_failed = register_all(&sh_worker).unwrap_or_default();
            set_failed(last_failed.clone());
            let _ = sh_worker.app.emit_to("island", "shortcuts:status", json!({ "failed": last_failed }));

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
                            HOTKEY_APPROVE => "allow",
                            HOTKEY_DENY => "deny",
                            HOTKEY_ISLAND => "island",
                            _ => continue,
                        };
                        // Out on the desktop the prompt is over her head
                        // (panel.ts holderOf): approve and deny go to her window.
                        let to = if which != "island" && crate::pet::is_shown(&sh_worker) { "pet" } else { "island" };
                        let _ = sh_worker.app.emit_to(to, "island:hotkey", json!({ "which": which }));
                    }
                    WM_USER_RELOAD => {
                        let Some(failed) = register_all(&sh_worker) else { continue };
                        let changed = failed != last_failed;
                        last_failed = failed.clone();
                        set_failed(failed.clone());
                        let _ = sh_worker.app.emit_to("island", "shortcuts:status", json!({ "failed": failed }));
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
}

// A Mac's global hotkeys: Carbon's RegisterEventHotKey (no Accessibility
// permission needed, as hotkeys register in the window server for the
// whole login session). The keys are registered and let go on the main
// thread, where Carbon's application event target lives.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;
    use tauri::Emitter;

    #[repr(C)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    #[repr(C)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    type EventRef = *mut c_void;
    type EventTargetRef = *mut c_void;
    type EventHotKeyRef = *mut c_void;
    type EventHandlerCallRef = *mut c_void;
    type EventHandlerUPP = extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> i32;

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn GetApplicationEventTarget() -> EventTargetRef;
        fn InstallEventHandler(target: EventTargetRef, handler: EventHandlerUPP, num_types: usize, list: *const EventTypeSpec, user_data: *mut c_void, out_ref: *mut *mut c_void) -> i32;
        fn RegisterEventHotKey(in_hot_key_code: u32, in_hot_key_modifiers: u32, in_hot_key_id: EventHotKeyID, in_target: EventTargetRef, in_options: u32, out_ref: *mut EventHotKeyRef) -> i32;
        fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> i32;
        fn GetEventParameter(event: EventRef, name: u32, desired_type: u32, actual_type: *mut u32, max_size: usize, actual_size: *mut usize, data: *mut c_void) -> i32;
    }

    // FourCCs: 'keyb', '----', 'hkid', and her own signature 'waku'.
    const EVENT_CLASS_KEYBOARD: u32 = 0x6b65_7962;
    const EVENT_HOTKEY_PRESSED: u32 = 5;
    const PARAM_DIRECT_OBJECT: u32 = 0x2d2d_2d2d;
    const TYPE_EVENT_HOTKEY_ID: u32 = 0x686b_6964;
    const SIGNATURE: u32 = 0x7761_6b75;

    /// 和 Windows 侧同号的快捷键：1 允许处理、2 拒绝、3 打开/收起灵动岛。
    const HOTKEY_APPROVE: u32 = 1;
    const HOTKEY_DENY: u32 = 2;
    const HOTKEY_ISLAND: u32 = 3;

    static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
    static PAUSED: AtomicBool = AtomicBool::new(false);
    static REFS: Lock<Vec<usize>> = Lock::new("shortcuts::REFS", Vec::new());
    static HANDLER: Lock<bool> = Lock::new("shortcuts::HANDLER", false);

    extern "C" fn on_hotkey(_call: EventHandlerCallRef, event: EventRef, _data: *mut c_void) -> i32 {
        let mut hkid = EventHotKeyID { signature: 0, id: 0 };
        // SAFETY: our own struct; the event belongs to Carbon for this call.
        let ok = unsafe { GetEventParameter(event, PARAM_DIRECT_OBJECT, TYPE_EVENT_HOTKEY_ID, null_mut(), std::mem::size_of::<EventHotKeyID>(), null_mut(), &mut hkid as *mut _ as *mut c_void) };
        if ok != 0 || hkid.signature != SIGNATURE {
            return 0;
        }
        let Some(app) = APP.get() else { return 0 };
        let which = match hkid.id {
            HOTKEY_APPROVE => "allow",
            HOTKEY_DENY => "deny",
            HOTKEY_ISLAND => "island",
            _ => return 0,
        };
        let sh = crate::shared(app);
        let to = if which != "island" && crate::pet::is_shown(&sh) { "pet" } else { "island" };
        let _ = app.emit_to(to, "island:hotkey", json!({ "which": which }));
        0
    }

    // Windows' modifier flags and virtual-key numbers (parse_shortcut) to
    // Carbon's: optionKey, controlKey, shiftKey; and the virtual key code.
    fn modifiers(m: u32) -> u32 {
        let mut out = 0;
        if m & MOD_ALT != 0 {
            out |= 0x0800;
        }
        if m & MOD_CONTROL != 0 {
            out |= 0x1000;
        }
        if m & MOD_SHIFT != 0 {
            out |= 0x0200;
        }
        out
    }

    fn key_code(vk: u32) -> Option<u32> {
        const LETTERS: [(u32, u32); 26] = [
            (b'A' as u32, 0x00), (b'S' as u32, 0x01), (b'D' as u32, 0x02), (b'F' as u32, 0x03), (b'H' as u32, 0x04), (b'G' as u32, 0x05),
            (b'Z' as u32, 0x06), (b'X' as u32, 0x07), (b'C' as u32, 0x08), (b'V' as u32, 0x09), (b'B' as u32, 0x0B), (b'Q' as u32, 0x0C),
            (b'W' as u32, 0x0D), (b'E' as u32, 0x0E), (b'R' as u32, 0x0F), (b'Y' as u32, 0x10), (b'T' as u32, 0x11), (b'O' as u32, 0x1F),
            (b'U' as u32, 0x20), (b'I' as u32, 0x22), (b'P' as u32, 0x23), (b'L' as u32, 0x25), (b'J' as u32, 0x26), (b'K' as u32, 0x28),
            (b'N' as u32, 0x2D), (b'M' as u32, 0x2E),
        ];
        const DIGITS: [(u32, u32); 10] = [
            (b'1' as u32, 0x12), (b'2' as u32, 0x13), (b'3' as u32, 0x14), (b'4' as u32, 0x15), (b'6' as u32, 0x16), (b'5' as u32, 0x17),
            (b'9' as u32, 0x19), (b'7' as u32, 0x1A), (b'8' as u32, 0x1C), (b'0' as u32, 0x1D),
        ];
        if let Some((_, code)) = LETTERS.iter().chain(DIGITS.iter()).find(|(v, _)| *v == vk) {
            return Some(*code);
        }
        match vk {
            0x0D => Some(0x24), // Return
            0x20 => Some(0x31), // Space
            0x09 => Some(0x30), // Tab
            0x1B => Some(0x35), // Escape
            0x70..=0x7B => {
                const F: [u32; 12] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F];
                F.get((vk - 0x70) as usize).copied()
            }
            _ => None,
        }
    }

    fn apply() {
        let Some(app) = APP.get() else { return };
        let sh = crate::shared(app);
        {
            let mut refs = REFS.lock().unwrap();
            for r in refs.drain(..) {
                // SAFETY: a reference Carbon gave us.
                unsafe { UnregisterEventHotKey(r as EventHotKeyRef) };
            }
        }
        if PAUSED.load(Ordering::SeqCst) && sh.settings_open() {
            return;
        }
        let fail = if !sh.config().shortcuts_enabled || sh.config().dnd || sh.is_fullscreen() {
            Vec::new()
        } else {
            let approve = sh.config().shortcut_approve.as_deref().unwrap_or("Alt+Y").to_string();
            let deny = sh.config().shortcut_deny.as_deref().unwrap_or("Alt+N").to_string();
            let island = sh.config().shortcut_island.as_deref().unwrap_or("Alt+W").to_string();
            let list = [(HOTKEY_APPROVE, "shortcutApprove", &approve), (HOTKEY_DENY, "shortcutDeny", &deny), (HOTKEY_ISLAND, "shortcutIsland", &island)];
            let mut failed = Vec::new();
            for (id, name, spec) in list {
                if spec.trim().is_empty() {
                    continue;
                }
                let Some((m, vk)) = parse_shortcut(spec) else {
                    failed.push(name.to_string());
                    continue;
                };
                let Some(code) = key_code(vk) else {
                    failed.push(name.to_string());
                    continue;
                };
                let mut r: EventHotKeyRef = null_mut();
                // SAFETY: our own out-pointer; Carbon holds the hotkey until
                // it is unregistered.
                let status = unsafe { RegisterEventHotKey(code, modifiers(m), EventHotKeyID { signature: SIGNATURE, id }, GetApplicationEventTarget(), 0, &mut r) };
                if status == 0 && !r.is_null() {
                    REFS.lock().unwrap().push(r as usize);
                } else {
                    sh.log(&format!("shortcut {name} ({spec}) register failed: {status}"));
                    failed.push(name.to_string());
                }
            }
            failed
        };
        set_failed(fail.clone());
        let _ = app.emit_to("island", "shortcuts:status", json!({ "failed": fail }));
    }

    fn ensure_handler() {
        let mut installed = HANDLER.lock().unwrap();
        if *installed {
            return;
        }
        let spec = EventTypeSpec { event_class: EVENT_CLASS_KEYBOARD, event_kind: EVENT_HOTKEY_PRESSED };
        let mut href: *mut c_void = null_mut();
        // SAFETY: Carbon installs our handler for the keyboard hotkey events.
        let status = unsafe { InstallEventHandler(GetApplicationEventTarget(), on_hotkey, 1, &spec, null_mut(), &mut href) };
        *installed = status == 0;
    }

    pub fn start(sh: Arc<Shared>) {
        let _ = APP.set(sh.app.clone());
        let _ = sh.app.run_on_main_thread(|| {
            ensure_handler();
            apply();
        });
    }

    pub fn reload() {
        if let Some(app) = APP.get() {
            let app = app.clone();
            let _ = app.run_on_main_thread(apply);
        }
    }

    pub fn pause(on: bool) {
        if PAUSED.swap(on, Ordering::SeqCst) != on {
            reload();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_parser_validation() {
        // Empty / whitespace
        assert_eq!(parse_shortcut(""), None);
        assert_eq!(parse_shortcut("   "), None);

        // Single key without modifier (must be rejected)
        assert_eq!(parse_shortcut("Y"), None);
        assert_eq!(parse_shortcut("Space"), None);
        assert_eq!(parse_shortcut("Enter"), None);

        // Shift only (must be rejected)
        assert_eq!(parse_shortcut("Shift+Y"), None);
        assert_eq!(parse_shortcut("Shift+F5"), None);

        // Win combinations (must be rejected for RegisterHotKey)
        assert_eq!(parse_shortcut("Win+W"), None);
        assert_eq!(parse_shortcut("Win+N"), None);
        assert_eq!(parse_shortcut("Meta+Y"), None);

        // Valid Alt and Ctrl combinations
        assert_eq!(parse_shortcut("Alt+Y"), Some((MOD_NOREPEAT | MOD_ALT, b'Y' as u32)));
        assert_eq!(parse_shortcut("alt+n"), Some((MOD_NOREPEAT | MOD_ALT, b'N' as u32)));
        assert_eq!(parse_shortcut("Ctrl+Shift+F5"), Some((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 0x74)));
        assert_eq!(parse_shortcut("Alt+Space"), Some((MOD_NOREPEAT | MOD_ALT, 0x20)));
        assert_eq!(parse_shortcut("Ctrl+Enter"), Some((MOD_NOREPEAT | MOD_CONTROL, 0x0D)));
    }

    #[test]
    fn shortcut_duplicates() {
        assert!(has_duplicates(&["Alt+Y", "Alt+y"]));
        assert!(has_duplicates(&["Alt+Y", "Alt+N", "Alt+Y"]));
        assert!(has_duplicates(&["Ctrl+Y", "Control+y"]));
        assert!(!has_duplicates(&["Alt+Y", "Alt+N", "Alt+W"]));
        assert!(!has_duplicates(&["Alt+Y", "", ""]));
    }
}

pub fn start(sh: &Arc<Shared>) {
    #[cfg(windows)]
    win::start_worker(sh.clone());
    #[cfg(target_os = "macos")]
    mac::start(sh.clone());
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = sh;
}

pub fn update(sh: &Arc<Shared>) {
    #[cfg(windows)]
    win::notify_reload();
    #[cfg(target_os = "macos")]
    {
        let _ = sh;
        mac::reload();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = sh;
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
