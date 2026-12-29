// A Mac's global hotkeys: Carbon's RegisterEventHotKey (no Accessibility
// permission needed, as hotkeys register in the window server for the
// whole login session). The keys are registered and let go on the main
// thread, where Carbon's application event target lives.
use super::*;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use waku_desktop::shortcuts::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};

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

static HOST: std::sync::OnceLock<Arc<dyn Host>> = std::sync::OnceLock::new();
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
    let Some(sh) = HOST.get() else { return 0 };
    let which = match hkid.id {
        HOTKEY_APPROVE => Shortcut::Approve,
        HOTKEY_DENY => Shortcut::Deny,
        HOTKEY_ISLAND => Shortcut::Island,
        _ => return 0,
    };
    sh.pressed(which);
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
    let Some(sh) = HOST.get() else { return };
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
    let cfg = sh.config();
    let fail = if !cfg.shortcuts_enabled || cfg.dnd || sh.is_fullscreen() {
        Vec::new()
    } else {
        let approve = cfg.shortcut_approve.as_deref().unwrap_or("Alt+Y").to_string();
        let deny = cfg.shortcut_deny.as_deref().unwrap_or("Alt+N").to_string();
        let island = cfg.shortcut_island.as_deref().unwrap_or("Alt+W").to_string();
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
    sh.status(&fail);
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

pub fn start(sh: Arc<dyn Host>) {
    let _ = HOST.set(sh.clone());
    sh.on_main(|| {
        ensure_handler();
        apply();
    });
}

pub fn reload() {
    if let Some(sh) = HOST.get() {
        sh.on_main(apply);
    }
}

pub fn pause(on: bool) {
    if PAUSED.swap(on, Ordering::SeqCst) != on {
        reload();
    }
}
