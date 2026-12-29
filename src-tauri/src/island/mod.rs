// Her home's window (the page draws it, src/pet/island.ts), by display:
//   island  a black pill at the top centre, or at a top corner (islandPos,
//           zhoupengjie/Wakuwaku#59, see fit); or along the foot of the
//           screen, laid over Windows' own taskbar, which stays as it is
//           (islandEdge taskbar, zhoupengjie/Wakuwaku#105), or, there, its
//           capsule inside the taskbar itself (islandEmbed, embed.rs), this
//           window only for what opens from it
//   taskbar a strip along the bottom in place of Windows' own, which is put
//           away while it is up, its tray taken over (taskbar/); what
//           opens grows up from it, into room kept above it (appbar.rs)
// Both stay up while she is out, and do the talking.
//
// Pulled out of her home, she becomes the pet window (carried under the
// cursor while the button is still held on the home); brought close to it
// again, it reaches for her and takes her back.
//
// Sizes here are logical (the page's) unless they say physical.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc};

use serde_json::{json, Value};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

use crate::pointer::Mode;
use crate::screen::Area;
use crate::appbar::Edge;
use crate::{appbar, taskbar, Shared};
use crate::lock::Lock;

#[cfg(windows)]
use waku_desktop::island::used;
pub use waku_desktop::island::{Reach, Side, SLIM_H, TASKBAR_H, valid_scale};
use waku_desktop::island::{
    about, call_look, closed_rect, lay_steps, thickness, window_at, zoom_for,
    Step, Stow, CAPSULE_HALF, COMPACT_H, TASKBAR_SEAT, TOP,
};

// Her native handle never leaves the desktop. Its layout and hit tests
// share the same lock so each observation still sees a consistent frame.
#[derive(Default)]
pub struct Island {
    hwnd: isize,
    layout: waku_desktop::island::Island,
}

impl std::ops::Deref for Island {
    type Target = waku_desktop::island::Island;
    fn deref(&self) -> &Self::Target { &self.layout }
}

impl std::ops::DerefMut for Island {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.layout }
}

fn window(sh: &Shared) -> Option<WebviewWindow> {
    // None once the window is no more: gone with Explorer's taskbar (its
    // child, embed.rs, which starts her anew). Tauri still has it, and
    // tao's calls about its place and size (outer_size, outer_position,
    // set_size) panic on a window that is no more ("Unexpected
    // GetWindowRect failure", "adjust_window_rect failed"), and the
    // release build aborts on a panic: she died with Explorer in the test
    // VM (2026-11-07), and her quitting process left a panic record after
    // the first fix (lay alone looked).
    sh.app.get_webview_window("island").filter(alive)
}

// Whether the window still exists (see window).
fn alive(win: &WebviewWindow) -> bool {
    #[cfg(windows)]
    {
        crate::embed::is_window(crate::main_wait::hwnd(&win).unwrap_or(0))
    }
    #[cfg(not(windows))]
    {
        let _ = win;
        true
    }
}

// Up whenever she is in sight, home or out; or risen for the settings; or
// the settings open in it, whatever they just hid (she, do not disturb):
// they never go from under the person, only once closed.
// The taskbar is up whatever hides her (out of sight, do not disturb): it is
// the person's taskbar; only an app full screen hides it, as Windows' own.
pub fn is_shown(sh: &Shared) -> bool {
    // Nor while another copy of her holds the taskbar (taskbar/win/hold.rs waiting).
    let up = if sh.home() == "taskbar" { !sh.is_fullscreen() && !taskbar::waiting() } else { sh.is_visible() };
    let isl = sh.island.lock().unwrap();
    // Inside Windows' taskbar (embed.rs) with no room for the capsule: hidden
    // until there is, but for the settings and the prompts, which rise.
    if up && isl.embedded && isl.cap.is_none() {
        return isl.temp || isl.settings_open || isl.for_asks;
    }
    up || isl.temp || isl.settings_open || isl.for_asks
}

// Its window's handle, once made (0 before).
pub fn hwnd(sh: &Shared) -> isize {
    sh.island.lock().unwrap().hwnd
}

// Its handle and whether its window is shown, read together, and f run
// before either can change: the plate's wish (backplate.rs set) goes in so,
// and the window hidden meanwhile (show_or_hide) never leaves a plate
// standing over the screen on its own (zhoupengjie/Wakuwaku#112).
pub fn with_shown<R>(sh: &Shared, f: impl FnOnce(isize, bool) -> R) -> R {
    let isl = sh.island.lock().unwrap();
    f(isl.hwnd, isl.shown)
}

// Where its window is (physical) and its scale: the page's px to the screen's.
// The page's, as it told it (page_sf): Windows' text size makes it bigger
// than its display's (110% at 150%: 1.65), the windows' live pictures
// smaller than their cards' rooms and up to the left of them else, the tray's
// icons told where they are not (zhoupengjie/Wakuwaku#90).
pub fn origin(sh: &Shared) -> ((i32, i32), f64) {
    let isl = sh.island.lock().unwrap();
    (isl.pos, isl.page_sf())
}

// Where its window is and its size (physical), and its scale (the page's, as origin).
pub fn frame(sh: &Shared) -> ((i32, i32), (i32, i32), f64) {
    let isl = sh.island.lock().unwrap();
    (isl.pos, isl.size, isl.page_sf())
}

fn set_ignore(sh: &Shared, ignore: Option<bool>) {
    if let (Some(ignore), Some(win)) = (ignore, window(sh)) {
        sh.log(&format!("island: mouse {}", if ignore { "passes through" } else { "caught" }));
        let _ = win.set_ignore_cursor_events(ignore);
    }
}

// The screen's edge her taskbar is along (taskbarEdge); split, the top: her
// strip is the top bar, Start and the programs in the dock (bars.rs).
pub fn edge(sh: &Shared) -> Edge {
    if is_split(sh) {
        return Edge::Top;
    }
    Edge::of(sh.config().taskbar_edge.as_deref().unwrap_or("bottom"))
}

// The top bar and the dock (display split, a home beside the island and the
// taskbar, docs/design/specs/dock-topbar.md): her taskbar split in two, a
// top bar (the strip, here) and a dock at the foot with Start and the
// programs (bars.rs); a taskbar as her windows have it (Shared::home).
pub fn is_split(sh: &Shared) -> bool {
    sh.config().display.as_deref() == Some("split")
}

// The strip's thickness (logical): Windows' own, or split, the top bar's
// (splitBar: 32 unless set to 48).
pub fn strip_h(sh: &Shared) -> f64 {
    if is_split(sh) && sh.config().split_bar != Some(48) { SLIM_H } else { TASKBAR_H }
}

// Split, the dock kept in the room Windows' own keeps along the foot
// (splitDock room), maximized windows stopping at it; else (hide, the
// default) it keeps none and steps out of the way of a window touching it.
pub fn dock_keeps_room(sh: &Shared) -> bool {
    is_split(sh) && sh.config().split_dock.as_deref() == Some("room")
}

// The edge of the strips on the other displays (bars.rs): hers, or split,
// the bottom, as they are now.
pub fn bars_edge(sh: &Shared) -> Edge {
    if is_split(sh) { Edge::Bottom } else { edge(sh) }
}

// The display chosen for her home (the setting homeDisplay, a display's key
// as screen.rs keeps it: zhoupengjie/Wakuwaku#104), while it is attached;
// none chosen (the default), or it unplugged, none.
fn chosen(sh: &Shared, screens: &crate::screen::Screens) -> Option<Area> {
    let key = sh.config().home_display.clone();
    screens.by_key(key.as_str().filter(|k| !k.is_empty())?)
}

// Her display's scale: the chosen one's, else the primary's (taskbar/
// draws its icons at it). Not where the window is: asked on the taskbar's
// threads, which the window's own state is not read on.
#[cfg(windows)]
pub fn scale(sh: &Shared) -> f64 {
    let screens = sh.screens();
    chosen(sh, &screens).or(screens.primary).map_or(1.0, |a| a.sf)
}

// The display it is on: the one chosen (#104), else where it is, else the primary one.
fn area(sh: &Shared) -> Option<Area> {
    let screens = sh.screens();
    if let Some(a) = chosen(sh, &screens) {
        return Some(a);
    }
    let at = {
        let isl = sh.island.lock().unwrap();
        (isl.created && isl.size.0 > 0).then(|| (isl.pos.0 + isl.size.0 / 2, isl.pos.1 + isl.size.1 / 2))
    };
    match at {
        Some((x, y)) => screens.near(x, y),
        None => screens.primary,
    }
}

// The display it is on (x, y, w, h), as area finds it.
pub fn display(sh: &Shared) -> Option<(i32, i32, i32, i32)> {
    area(sh).map(|a| a.mon)
}

// Where the window goes, by home. Returns the physical rect if it moved.
fn fit(sh: &Shared) -> Option<((i32, i32), (i32, i32))> {
    let home = sh.home();
    let edge = edge(sh);
    let area = area(sh)?;
    let wanted = Side::of(sh.config().island_pos.as_deref().unwrap_or("center"));
    // In Windows' own taskbar instead of at the top of the screen (islandEdge
    // taskbar, #105): along its edge, the bottom or the top, while Explorer's
    // taskbar is shown there; along the foot of the work area with none.
    let in_bar = home != "taskbar" && sh.config().island_edge.as_deref() == Some("taskbar");
    let bar = in_bar.then(|| crate::shell::shown_bar(area.mon)).flatten().filter(|(_, _, e)| matches!(e, Edge::Top | Edge::Bottom));
    let low = in_bar && !matches!(bar, Some((_, _, Edge::Top)));
    let thick = strip_h(sh);
    let mut isl = sh.island.lock().unwrap();
    isl.sf = area.sf;
    let mut size = isl.size_for(home, &area, edge, thick, low);
    let pos = match home {
        // The window's edge on the strip's outer one, the room inside it.
        "taskbar" => window_at(edge, isl.strip_now(edge, area.mon).unwrap_or_else(|| edge.strip(area.mon, (thick * area.sf).round() as i32)), size),
        // On a Mac the notch's place, over the menu bar (notch.rs), the
        // centre at the top whatever the settings; elsewhere at the top of
        // the work area (below a taskbar that sits at the top), at the side
        // islandPos says (zhoupengjie/Wakuwaku#59): the centre, or a top
        // corner. The page is told the side (pet:update islandAt) and lays
        // the island out at that side of its window by it, never by the
        // setting itself; the closed island (closed_rect) and her seat
        // follow it too. In Windows' taskbar (islandEdge taskbar,
        // zhoupengjie/Wakuwaku#105), the same, told the edge as well
        // (islandEdge, islandStrip): over Windows' own taskbar shown along
        // the bottom or the top of her display, the work area stopping at
        // it (not one hidden, nor one slid away: shell.rs shown_bar), the
        // window's foot on the screen's (its top on the screen's top, for a
        // taskbar there) and the closed island centred in the strip (foot);
        // her capsule inside the taskbar (embed.rs), the window about it.
        // With no such taskbar (along a side, or hiding itself), on the work
        // area's foot, the island TOP up from it as from the top. Windows'
        // taskbar is left as it is, shown, and whatever Start11 and the like
        // make of it: the island home never puts it away.
        _ => match crate::notch::at_top(area.mon, size.0) {
            Some(pos) => {
                isl.at = Side::Center;
                isl.bottom = false;
                isl.strip = None;
                isl.mx = None;
                size = isl.size_for(home, &area, edge, thick, false);
                pos
            }
            None if in_bar => {
                let strip = bar.map(|(_, s, _)| s);
                isl.at = wanted;
                isl.bottom = low;
                isl.strip = strip.map(|s| s.3);
                // Along the bottom its foot on the strip's foot (the work
                // area's with no strip), along the top its top on the strip's.
                let foot = strip.map_or(area.y + area.h, |s| s.1 + s.3);
                let y = if low { foot - size.1 } else { strip.map_or(area.y, |s| s.1) };
                // Her capsule inside Windows' taskbar (embed.rs): the window
                // about it, the page told where its middle lies in it (mx).
                match isl.cap.filter(|_| isl.embedded) {
                    Some(cap) => {
                        let (x, mx) = about(&area, cap, size.0);
                        isl.mx = Some(mx);
                        (x, y)
                    }
                    None => {
                        isl.mx = None;
                        if low { wanted.place_above(&area, size, foot) } else { (wanted.place(&area, size.0).0, y) }
                    }
                }
            }
            None => {
                isl.at = wanted;
                isl.bottom = false;
                isl.strip = None;
                isl.mx = None;
                wanted.place(&area, size.0)
            }
        },
    };
    if (pos, size) == (isl.pos, isl.size) {
        return None;
    }
    isl.pos = pos;
    isl.size = size;
    Some((pos, size))
}

// The side its window is at the top of the screen (the centre on the
// taskbar), for the page (shared.rs payload islandAt).
pub fn side(sh: &Shared) -> Side {
    sh.island.lock().unwrap().at
}

// The edge of the screen its window is along, for the page (payload
// islandEdge): the bottom (islandEdge taskbar, zhoupengjie/Wakuwaku#105,
// with Windows' taskbar along the bottom or none shown), or the top (as
// ever, or with Windows' taskbar along the top; on the taskbar home too).
pub fn edge_name(sh: &Shared) -> &'static str {
    if sh.island.lock().unwrap().bottom { "bottom" } else { "top" }
}

// Windows' own taskbar's thickness (physical) along the edge the island
// is along, for the page (payload islandStrip); 0 with none there.
pub fn strip_under(sh: &Shared) -> i32 {
    sh.island.lock().unwrap().strip.unwrap_or(0)
}

fn at_bottom(sh: &Shared) -> bool {
    sh.island.lock().unwrap().bottom
}

// Its parts, each in a file of its own; named here for the others (each
// has `use super::*`) and, what other modules call, for the crate.
mod front;
mod handoff;
mod pointer;
mod stow;
mod strip;
mod window;
pub use front::*;
pub use handoff::*;
pub use pointer::*;
pub use stow::*;
pub use strip::*;
pub use window::*;

// Keep the live thumbnail windows above her when the island comes forward.
fn raise_top(hwnd: isize) {
    crate::tasks::raise_top(hwnd);
    crate::taskbar::thumbs_on_top();
}
