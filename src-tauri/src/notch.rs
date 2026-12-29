// Her island at the top of a Mac's screen, as the notch is: its window over
// the menu bar, and the band there (the notch's height, or the menu bar's on a
// display without one) and the notch's width told to the page (island:top),
// so the compact island wraps round the notch and nothing under the menu bar
// is covered. Elsewhere nothing: the island stays under the screen's top.

use crate::Shared;
use crate::lock::Lock;

// The band last told (height, notch width), so the log has a line only when
// it changes, and so it is known whether her island sits in a notch.
static TOLD: Lock<Option<(f64, f64)>> = Lock::new("notch::TOLD", None);

// Her island is in a notch, where it is out of the way (island.ts aside):
// her home there is out of sight, so she is never sent into it by a gesture
// that is easily made by mistake (a double-click, a drag towards it).
pub fn in_notch() -> bool {
    TOLD.lock().unwrap().is_some_and(|(_, notch)| notch > 0.0)
}

#[cfg(target_os = "macos")]
pub fn settle(sh: &Shared) {
    use serde_json::json;
    use tauri::{Emitter, Manager};

    let Some(win) = sh.app.get_webview_window("island") else { return };
    let sh = crate::shared(&sh.app);
    let w = win.clone();
    let _ = win.run_on_main_thread(move || {
        let Ok(ns) = w.ns_window() else { return };
        // SAFETY: the island owns this NSWindow and this is its main thread.
        let (height, notch) = unsafe { waku_platform::notch::raise(ns) };
        if TOLD.lock().unwrap().replace((height, notch)) != Some((height, notch)) {
            sh.log(&format!("island: over the menu bar; the band at the screen's top {height} px, the notch {notch} px wide"));
        }
        let _ = sh.app.emit_to("island", "island:top", json!({ "height": height, "notch": notch }));
    });
}

#[cfg(not(target_os = "macos"))]
pub fn settle(_sh: &Shared) {}

// Where the island's window goes on a Mac: the middle of the display's top
// edge, the notch's place (physical px of the display (x, y, w, h)).
#[cfg(target_os = "macos")]
pub fn at_top(mon: (i32, i32, i32, i32), width: i32) -> Option<(i32, i32)> {
    Some((mon.0 + (mon.2 - width) / 2, mon.1))
}

#[cfg(not(target_os = "macos"))]
pub fn at_top(_mon: (i32, i32, i32, i32), _width: i32) -> Option<(i32, i32)> {
    None
}
