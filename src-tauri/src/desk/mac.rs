// A Mac's desktop widgets: a window for each display at the desktop's level,
// just over its icons and under every program's window, in every Space,
// never the focus, its clicks passing through except where a widget is.
// The desktop's icons are Finder's (Accessibility's to place), not read
// here; Ctrl is read from the keyboard's own state.
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Instant;

use objc2::runtime::AnyObject;
use objc2::msg_send;

use crate::lock::Lock;
use crate::Shared;

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    fn CGWindowLevelForKey(key: i32) -> i32;
}

// kCGDesktopIconWindowLevelKey, kCGEventSourceStateHIDSystemState, kVK_Control.
const DESKTOP_ICON_LEVEL_KEY: i32 = 18;
const HID_SYSTEM_STATE: i32 = 1;
const KEY_CONTROL: u16 = 59;

static CTRL_AT: Lock<Option<(bool, Instant)>> = Lock::new("desk::CTRL_AT", None);
static STARTED: Lock<Vec<isize>> = Lock::new("desk::STARTED", Vec::new());

pub fn device_of(_name: &str) -> Option<String> {
    None
}

pub fn start(_sh: &Arc<Shared>) {}

// On the main thread: AppKit's windows are touched there. From the main
// thread the closure runs as it is; from another, dispatch_sync waits for it.
fn on_main(f: impl FnOnce() + 'static) {
    use block2::RcBlock;
    use std::sync::{Arc as StdArc, Mutex};

    #[link(name = "System")]
    extern "C" {
        // dispatch_get_main_queue() is a macro for the main queue's struct.
        static _dispatch_main_q: u8;
        fn dispatch_sync(queue: *mut c_void, block: *mut c_void);
    }

    // SAFETY: pthread_main_np answers whether this is the main thread.
    if unsafe { libc::pthread_main_np() } != 0 {
        f();
        return;
    }
    let call = StdArc::new(Mutex::new(Some(f)));
    let call2 = call.clone();
    let block = RcBlock::new(move || {
        if let Some(f) = call2.lock().unwrap().take() {
            f();
        }
    });
    // SAFETY: our own block, run on the main queue before dispatch_sync returns.
    unsafe {
        let main = &_dispatch_main_q as *const u8 as *mut c_void;
        dispatch_sync(main, &*block as *const _ as *mut c_void);
    }
}

// Shown without taking the focus from anything, over the desktop's icons
// and under every program's window, in every Space.
pub fn show_quiet(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    STARTED.lock().unwrap().push(hwnd);
    on_main(move || {
        // SAFETY: the NSWindow Tauri made for the desk's page, on the main
        // thread; its level is a plain NSInteger.
        unsafe {
            let win = hwnd as *mut AnyObject;
            let level = CGWindowLevelForKey(DESKTOP_ICON_LEVEL_KEY) + 1;
            let _: () = msg_send![win, setLevel: level as isize];
            // NSWindowCollectionBehavior: CanJoinAllSpaces (1 << 0) |
            // Stationary (1 << 4) | IgnoresCycle (1 << 6).
            let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6);
            let _: () = msg_send![win, setCollectionBehavior: behavior];
            let _: () = msg_send![win, setIgnoresMouseEvents: true];
            let _: () = msg_send![win, setHidesOnDeactivate: false];
            let _: () = msg_send![win, orderFrontRegardless];
        }
    });
}

// Whether the window takes the mouse now (over a widget) or lets it pass.
pub fn set_through(hwnd: isize, through: bool) {
    if hwnd == 0 {
        return;
    }
    on_main(move || {
        // SAFETY: the desk's own NSWindow, on the main thread.
        unsafe {
            let win = hwnd as *mut AnyObject;
            let _: () = msg_send![win, setIgnoresMouseEvents: through];
        }
    });
}

// Whether the desktop is shown over every window (Windows' Win+D): a Mac
// slides the windows away and the desktop's own level stays where it is.
pub fn desktop_shown(_own: &[isize]) -> bool {
    false
}

pub fn keep_all_low() {}

pub fn wheel_to_icons(_x: i32, _y: i32, _delta: i32) -> bool {
    false
}

// The Control key's state from the keyboard's own (HID) state; when it last
// changed, for the log.
pub fn ctrl_down() -> bool {
    // SAFETY: a plain query of the keyboard's modifier state.
    let down = unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, KEY_CONTROL) };
    let mut at = CTRL_AT.lock().unwrap();
    match *at {
        Some((was, _)) if was == down => {}
        _ => *at = Some((down, Instant::now())),
    }
    down
}

pub fn ctrl_age() -> u32 {
    CTRL_AT.lock().unwrap().map(|(_, at)| at.elapsed().as_millis() as u32).unwrap_or(0)
}

pub fn stop() {}

pub fn arm_stale() {}

pub fn trace_this_thread() {}

// Finder's desktop icons are not read here: None, their places unknown.
pub fn icons(_mon: super::Mon, _sf: f64) -> Option<Vec<[f64; 4]>> {
    None
}
