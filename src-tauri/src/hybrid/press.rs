//! Close a non-activating surface when the user presses outside. As in the
//! taskbar's flyouts, only subscribe while open. No pointer polling or history.
use super::{active_bridge, Message};
use crate::{
    win32::{CallNextHookEx, GetModuleHandleW, SetWindowsHookExW, UnhookWindowsHookEx},
    Shared,
};
use std::{cell::Cell, ptr};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
};

thread_local! { static HOOK: Cell<isize> = const { Cell::new(0) }; }

pub fn watch(sh: &Shared, on: bool) {
    let _ = sh.app.run_on_main_thread(move || {
        HOOK.with(|hook| {
            // SAFETY: install and uninstall on the same thread with a message loop.
            unsafe {
                if on && hook.get() == 0 && super::active() {
                    hook.set(SetWindowsHookExW(
                        WH_MOUSE_LL,
                        press,
                        GetModuleHandleW(ptr::null()),
                        0,
                    ));
                } else if !on && hook.get() != 0 {
                    UnhookWindowsHookEx(hook.replace(0));
                }
            }
        })
    });
}

extern "system" fn press(code: i32, msg: usize, data: isize) -> isize {
    if code >= 0 && matches!(msg as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        if let Some(b) = active_bridge() {
            // SAFETY: for the mouse hook Windows supplies an MSLLHOOKSTRUCT.
            let at = unsafe { (*(data as *const MSLLHOOKSTRUCT)).pt };
            let _ = b.tx.try_send(Message::Pressed(at.x, at.y));
        }
    }
    // SAFETY: never consume a press.
    unsafe { CallNextHookEx(0, code, msg, data) }
}
