use super::{Island, Side, TOP};

// --- Out of the way of the window under it (zhoupengjie/Wakuwaku#49) ------------------
// At the top of the screen, the closed island lay over the window under it
// (a maximized browser's tab strip): a tab there was hard to reach or close,
// the island took the press. So, unless turned off (islandHideUnder), while
// a window lies under the closed island the page slides it up out of the
// way, a sliver left at the screen's edge and every press let through, as
// long as nothing wants the person (island-plate.ts setStow). Here: whether a
// window lies under it, looked at with the full screen's look (every 1.5 s,
// at once as the pointer comes near or its size changes); and the pointer
// calling it back down: resting at the screen's edge over it EDGE_MS with
// no button held (a press there is on the tab, as is one held, a tab or a
// window dragged up), or on the island. Once called it stays until the
// pointer has been away from about it (its band: the screen's top to a
// little below it) for LEAVE_MS.
pub const EDGE_PX: f64 = 2.0;
pub const EDGE_SIDE: f64 = 8.0;
pub const EDGE_MS: u128 = 350;
pub const BAND_SIDE: f64 = 24.0;
pub const BAND_BELOW: f64 = 12.0;
pub const LEAVE_MS: u128 = 600;

// The closed island on the screen (physical x, y, w, h), TOP below its
// window's top edge, or along the foot of the screen (#105) foot above the
// window's bottom edge: in the middle of the window's width, or at a
// corner (zhoupengjie/Wakuwaku#59) TOP in from the window's side there, as
// the page lays it out (anchor.ts, style.css isl-at-left / isl-at-right /
// isl-at-bottom); the stowed band and the edge that calls it down
// (call_look) follow from this. None before the page said its size, or in
// another home.
pub fn closed_rect(isl: &Island) -> Option<(i32, i32, i32, i32)> {
    // Inside Windows' taskbar (embed.rs): the capsule itself, wherever this window is.
    if isl.embedded {
        return isl.cap;
    }
    let (w, h) = isl.stow.closed;
    if !isl.created || w <= 0.0 || h <= 0.0 {
        return None;
    }
    // In the page's px, by its scale (origin).
    let sf = isl.page_sf();
    let (w, h) = ((w * sf).round() as i32, (h * sf).round() as i32);
    let top = (TOP * sf).round() as i32;
    let x = match isl.at {
        Side::Left => isl.pos.0 + top,
        Side::Right => isl.pos.0 + isl.size.0 - w - top,
        Side::Center => isl.pos.0 + (isl.size.0 - w) / 2,
    };
    // Along the bottom foot up from the window's foot; else foot down from
    // its top (TOP with no taskbar's strip there, centred in one along the top).
    let y = if isl.bottom { isl.pos.1 + isl.size.1 - (isl.foot() * sf).round() as i32 - h } else { isl.pos.1 + (isl.foot() * sf).round() as i32 };
    Some((x, y, w, h))
}

// One look at the pointer for it (poll; physical), at now; down: whether a
// button is held, asked only at the edge. Some(true) once it has called the
// island down, Some(false) once it has gone from it. Not while she is
// dragged past (passive), nor with no window under it.
pub fn call_look(isl: &mut Island, cursor: (i32, i32), passive: bool, now: std::time::Instant, down: impl FnOnce() -> bool) -> Option<bool> {
    let rect = closed_rect(isl).filter(|_| isl.stow.under && !passive);
    let (sf, top, over) = (isl.sf(), isl.pos.1, isl.ct.over);
    let s = &mut isl.stow;
    let Some((x, y, w, h)) = rect else {
        s.edge_since = None;
        s.away_since = None;
        s.pressed = false;
        return std::mem::take(&mut s.called).then_some(false);
    };
    let px = |v: f64| (v * sf).round() as i32;
    if s.called {
        let about = cursor.0 >= x - px(BAND_SIDE) && cursor.0 < x + w + px(BAND_SIDE) && cursor.1 >= top - 1 && cursor.1 < y + h + px(BAND_BELOW);
        if about || over {
            s.away_since = None;
            return None;
        }
        if now.duration_since(*s.away_since.get_or_insert(now)).as_millis() < LEAVE_MS {
            return None;
        }
        s.called = false;
        s.away_since = None;
        return Some(false);
    }
    // On it (the page's island taking the pointer): it is wanted there.
    if over {
        s.called = true;
        s.edge_since = None;
        return Some(true);
    }
    let at_edge = s.stowed && cursor.0 >= x - px(EDGE_SIDE) && cursor.0 < x + w + px(EDGE_SIDE) && cursor.1 >= top - 1 && cursor.1 < top + px(EDGE_PX).max(1);
    if !at_edge {
        s.edge_since = None;
        s.pressed = false;
        return None;
    }
    s.pressed = s.pressed || down();
    let since = *s.edge_since.get_or_insert(now);
    if s.pressed || now.duration_since(since).as_millis() < EDGE_MS {
        return None;
    }
    s.called = true;
    s.edge_since = None;
    Some(true)
}
