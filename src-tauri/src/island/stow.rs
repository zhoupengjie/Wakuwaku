// Out of the way of the window under it, and shown or hidden as she is.
use super::*;

// A window under the closed island, or none now: told the page as it
// changes (island:under).
pub fn look_under(sh: &Arc<Shared>) {
    // Kept as it was while it is not up, or nobody is about. Never along
    // the foot of the screen (#105): over Windows' taskbar, or on the work
    // area's foot, no window's top lies under the closed island.
    // The settings read before the island's lock: never two of Shared's at once.
    let asked = sh.home() == "island" && sh.config().island_hide_under;
    let (rect, wanted) = {
        let isl = sh.island.lock().unwrap();
        let wanted = asked && !isl.bottom && isl.strip.is_none();
        if wanted && (!isl.shown || sh.is_quiet()) {
            return;
        }
        (closed_rect(&isl), wanted)
    };
    let on = wanted && rect.is_some_and(crate::tasks::reaches_into);
    let called = {
        let mut isl = sh.island.lock().unwrap();
        if std::mem::replace(&mut isl.stow.under, on) == on {
            return;
        }
        // Nothing under it: nothing to call it down from.
        !on && std::mem::take(&mut isl.stow.called)
    };
    sh.log(&format!("island: {} {rect:?}", if on { "a window under it" } else { "no window under it now" }));
    let _ = sh.app.emit_to("island", "island:under", json!({ "on": on }));
    if called {
        let _ = sh.app.emit_to("island", "island:called", json!({ "on": false }));
    }
}

// The page's island at the top of the screen: up out of the way or not, and
// its closed size (logical). Of another size, looked at again at once.
pub fn set_stow(sh: &Shared, stowed: bool, width: f64, height: f64) {
    let resized = {
        let mut isl = sh.island.lock().unwrap();
        let s = &mut isl.stow;
        let size = (width.max(0.0), height.max(0.0));
        if stowed != s.stowed {
            sh.log(&format!("island: {}", if stowed { "up out of the way of the window under it" } else { "down again" }));
        }
        s.stowed = stowed;
        if !stowed {
            s.edge_since = None;
        }
        std::mem::replace(&mut s.closed, size) != size
    };
    if resized {
        crate::fullscreen::ask();
        // The capsule in Windows' taskbar laid again at its new size (embed.rs).
        crate::embed::look_soon();
    }
}

// Whether its page has said it is ready (for /health): never while no
// window is made for it (another copy holding the taskbar, taskbar/).
pub fn is_ready(sh: &Shared) -> bool {
    sh.island.lock().unwrap().ready
}

// Its page has its listeners up: draw, show, say hello.
pub fn ready(sh: &Arc<Shared>) {
    sh.log("island: page ready");
    // A new page knows of no maximized window yet (look_over_max), nor of
    // one under it (look_under), and has it down.
    OVER_MAX.store(false, Ordering::SeqCst);
    let pending = {
        let mut isl = sh.island.lock().unwrap();
        isl.ready = true;
        let closed = isl.stow.closed;
        isl.stow = Stow { closed, ..Stow::default() };
        isl.pending.take()
    };
    crate::fullscreen::ask();
    sh.redraw();
    taskbar::resend(sh.as_ref());
    tell_strip(sh, true);
    // The band at a Mac's screen top, now that the page hears it.
    crate::notch::settle(sh);
    sh.greet();
    // Taking the taskbar over: Windows' own laid over ours first, put away
    // under it, then turned to dust that settles into ours.
    let covered = handoff_cover(sh);
    apply_visibility(sh);
    if covered {
        handoff_ask(sh, json!({ "step": "go" }));
        sh.log("handoff: go");
    }
    if let Some(tab) = pending {
        let _ = sh.app.emit_to("island", "island:settings", json!({ "tab": tab }));
    }
}

pub fn apply_visibility(sh: &Arc<Shared>) {
    #[cfg(all(windows, feature = "hybrid"))]
    if crate::hybrid::refresh() { return; }
    // Told before it shows, so the strip never shows over the full screen;
    // told it is over once it has gone (or, the full screen gone, stays up).
    let over = over_full(sh);
    let told = sh.island.lock().unwrap().over_full;
    if over && !told {
        tell_over_full(sh, true);
    }
    show_or_hide(sh);
    if !over && told {
        tell_over_full(sh, false);
    }
    // Into Windows' taskbar or out of it, as it is used now (embed.rs).
    crate::embed::apply(sh);
}

// Up over an app full screen for the prompts alone (show_asks), her taskbar
// the home: the page shows her island and what opens from it, not the strip
// under them (style.css over-full), and the pointer goes through there to
// what is full screen. The whole taskbar, the tray and the clock, came up
// over the video with them (the test session, 2026-10-13). Not with the
// settings open: they stand on the strip.
pub(super) fn over_full(sh: &Shared) -> bool {
    sh.home() == "taskbar" && sh.is_fullscreen() && {
        let isl = sh.island.lock().unwrap();
        isl.for_asks && !isl.temp && !isl.settings_open
    }
}

pub(super) fn tell_over_full(sh: &Shared, on: bool) {
    sh.island.lock().unwrap().over_full = on;
    let _ = sh.app.emit_to("island", "island:over-full", json!({ "on": on }));
    sh.log(&format!("island: {}", if on { "over the full screen for the prompts alone, the strip unseen" } else { "the strip seen again" }));
}

pub(super) fn show_or_hide(sh: &Arc<Shared>) {
    // Another copy of her holding the taskbar: this one waits, its window
    // not shown over the other's.
    if sh.home() == "taskbar" {
        taskbar::look_for_other(sh.as_ref());
    }
    let want = is_shown(sh);
    let (created, ready, shown) = {
        let isl = sh.island.lock().unwrap();
        (isl.created, isl.ready, isl.shown)
    };
    if !created {
        if want {
            create(sh);
        }
        return;
    }
    if !ready {
        return;
    }
    if want {
        place(sh);
    } else {
        // The taskbar keeps the strip it holds while an app full screen
        // hides it; it takes none then: one taken with its window hidden
        // keeps no room (2026-10-10), so it waits for the window to show.
        // Given back, though, to another copy of her holding it too.
        let held = sh.island.lock().unwrap().bar_for.is_some();
        sync_bar(sh, sh.home() == "taskbar" && held && !taskbar::waiting());
    }
    if want == shown {
        return;
    }
    {
        let mut isl = sh.island.lock().unwrap();
        isl.shown = want;
        if !want {
            isl.holding = false;
            isl.reaching = false;
        }
    }
    if let Some(win) = window(sh) {
        let _ = if want { win.show() } else { win.hide() };
    }
    // The blur under the island goes with it, and comes back with it (backplate.rs).
    if want {
        crate::backplate::again();
    } else {
        crate::backplate::hide();
    }
    // Her taskbar on the other displays, as the settings say (bars.rs).
    crate::bars::sync(sh);
}
