//! Her dock and the strips on other displays.
use std::time::Instant;
use serde_json::{json, Value};
use waku_foundation::geometry::Edge;

pub type Mon = (i32, i32, i32, i32);

// The glass starts down in the page. Leave it there for its first frame,
// then tell it once (also on returning from full screen), then on changes.
#[derive(Default, PartialEq)]
pub enum DockPage {
    #[default]
    Waiting,
    Refresh,
    Current { through: bool },
}

// The dock out of the way of a window touching it (splitDock hide): a
// window's frame reaching into it (under, look_under), it slides down off
// the screen, a line left at the foot, and the pointer goes through to the
// window; the pointer resting at the foot of the screen calls it up
// (called), and it goes again once the pointer has been off it a while.
#[derive(Default)]
pub struct Stow {
    pub stowed: bool,
    pub page: DockPage,
    pub under: bool,
    pub called: bool,
    edge_since: Option<Instant>,
    pressed: bool,
    away_since: Option<Instant>,
}

impl Stow {
    // What to tell its page (down or up) and its window (click-through),
    // both from the same look. On return, set both again even if unchanged.
    pub fn changes(&mut self, stowed: bool, on: bool) -> (Option<bool>, Option<bool>) {
        if self.page == DockPage::Waiting {
            return (None, None);
        }
        let through = stowed || !on;
        let current = DockPage::Current { through };
        let tell = (self.page == DockPage::Refresh || self.stowed != stowed).then_some(stowed);
        let mouse = (self.page != current).then_some(through);
        self.stowed = stowed;
        self.page = current;
        (tell, mouse)
    }
}

// The dock: its window the band as high as Windows' room along the foot
// (logical), its glass 44 high and 2 px off the foot (bar.css .b-dock);
// out of the way, its top 3 px left on the screen (b-down), the line the
// pointer calls it up from.
pub const DOCK_H: f64 = 48.0;
const DOCK_GLASS: f64 = 44.0;
const DOCK_GAP: f64 = 2.0;
// The pointer this close to the foot of the screen (logical), this long, no
// button held meanwhile, calls it up (as her island at the top: island/
// call_look, but sooner: the user, 2026-11-02); off it (and this much
// beside or above it, or the foot of the screen) this long, it goes.
const DOCK_EDGE_PX: f64 = 2.0;
const DOCK_EDGE_MS: u128 = 150;
const DOCK_BAND: f64 = 12.0;
const DOCK_LEAVE_MS: u128 = 600;

// --- The dock (split) -----------------------------------------------------------------

// Its window (physical): the band along the display's foot, as high as
// Windows' room there.
pub fn dock_band(mon: Mon, sf: f64) -> Mon {
    let height = (DOCK_H * sf).round() as i32;
    (mon.0, mon.1 + mon.3 - height, mon.2, height)
}

// Where its glass is before its page says (physical): w wide (physical, no
// narrower than it is high, no wider than the display), its glass high at
// sf, in the middle of the display's foot DOCK_GAP off it.
pub fn dock_rect(mon: Mon, sf: f64, w: f64) -> Mon {
    let height = (DOCK_GLASS * sf).round() as i32;
    let gap = (DOCK_GAP * sf).round() as i32;
    let width = (w.round() as i32).clamp(height, mon.2.max(height));
    (mon.0 + (mon.2 - width) / 2, mon.1 + mon.3 - gap - height, width, height)
}

// A box of its page's (x, y, w, h, its px) on the screen, rounded outwards
// (where it is drawn and pressed; its plate goes inwards: backplate.rs on_screen).
pub fn outward((ox, oy): (i32, i32), sf: f64, (x, y, w, h): (f64, f64, f64, f64)) -> Mon {
    let (left, top) = ((x * sf).floor() as i32, (y * sf).floor() as i32);
    let (right, bottom) = (((x + w) * sf).ceil() as i32, ((y + h) * sf).ceil() as i32);
    (ox + left, oy + top, right - left, bottom - top)
}

// Out of the way or not, at one look: a window touching it (under), not
// kept up (keep), not called up by the pointer resting at the display's
// foot (cursor; mon, the display; sf its scale), or let go by it since.
// down: whether a button is held, asked only at the foot.
pub fn stow_look(s: &mut Stow, rect: Mon, mon: Mon, sf: f64, cursor: (i32, i32), keep: bool, now: Instant, down: impl FnOnce() -> bool) -> bool {
    let px = |v: f64| (v * sf).round() as i32;
    let foot = mon.1 + mon.3;
    // On it or this near it, down to the foot of the screen (the gap under
    // its glass is its own: the pointer resting there is on it).
    let on = |band: i32| cursor.0 >= rect.0 - band && cursor.0 < rect.0 + rect.2 + band && cursor.1 >= rect.1 - band && cursor.1 < foot;
    let at_foot = cursor.0 >= mon.0 && cursor.0 < mon.0 + mon.2 && cursor.1 >= foot - px(DOCK_EDGE_PX).max(1) && cursor.1 < foot;
    if keep || !s.under {
        s.called = false;
        s.edge_since = None;
        s.away_since = None;
        s.pressed = false;
        return false;
    }
    if s.called || (!s.stowed && on(0)) {
        s.called = true;
        // Up while the pointer is on it or near it, or still at the foot of
        // the screen it was called up from: gone from there and back, it was
        // let go and called again, over and over (the user, 2026-11-02).
        if on(px(DOCK_BAND)) || at_foot {
            s.away_since = None;
            return false;
        }
        if now.duration_since(*s.away_since.get_or_insert(now)).as_millis() < DOCK_LEAVE_MS {
            return false;
        }
        s.called = false;
        s.away_since = None;
        return true;
    }
    if !at_foot {
        s.edge_since = None;
        s.pressed = false;
        return true;
    }
    s.pressed = s.pressed || down();
    let since = *s.edge_since.get_or_insert(now);
    if s.pressed || now.duration_since(since).as_millis() < DOCK_EDGE_MS {
        return true;
    }
    s.called = true;
    s.edge_since = None;
    false
}

// The prompts waiting, for her capsule there (the appearance session's spec,
// 2026-10-13): how many, and "answer" when the one shown first is a
// question, "approve" otherwise (a permission, a plan); none when none wait.
pub fn waiting(views: &Value) -> Value {
    let list = views.as_array().map(Vec::as_slice).unwrap_or_default();
    match list.first() {
        Some(first) => json!({ "n": list.len(), "kind": if first["kind"] == "question" { "answer" } else { "approve" } }),
        None => Value::Null,
    }
}

// A page's px to the screen's: its devicePixelRatio as it told it, which
// Windows' text size makes bigger than the display's scale (sf) it is on
// (zhoupengjie/Wakuwaku#90); that scale where it told none.
pub fn page_scale(dpr: Option<f64>, sf: f64) -> f64 {
    crate::island::valid_scale(dpr).unwrap_or(sf)
}

// Where the list goes (physical): against the strip on the screen's side,
// centred on the button along it, within its display.
pub fn pop_rect(edge: Edge, strip: Mon, mon: Mon, button: Mon, (w, h): (i32, i32)) -> Mon {
    let along_x = (button.0 + button.2 / 2 - w / 2).clamp(mon.0, (mon.0 + mon.2 - w).max(mon.0));
    let along_y = (button.1 + button.3 / 2 - h / 2).clamp(mon.1, (mon.1 + mon.3 - h).max(mon.1));
    match edge {
        Edge::Bottom => (along_x, strip.1 - h, w, h),
        Edge::Top => (along_x, strip.1 + strip.3, w, h),
        Edge::Left => (strip.0 + strip.2, along_y, w, h),
        Edge::Right => (strip.0 - w, along_y, w, h),
    }
}

// The buttons a taskbar shows of all (taskbar/, each window with the
// display it is on, mon): on the main display all of them, unless only
// where open (2); on another display all of them (0), or only those of
// its own windows (1, 2), the pinned ones then on the main one alone.
pub fn buttons_for(all: &Value, mon: Mon, main: bool, spread: u32) -> Value {
    let on_it = |w: &Value| w["mon"].as_array().is_some_and(|m| m.iter().filter_map(Value::as_i64).map(|v| v as i32).eq([mon.0, mon.1, mon.2, mon.3]));
    let keep_all = spread == 0 || (main && spread == 1);
    let apps = all.as_array().into_iter().flatten().filter_map(|app| {
        let windows: Vec<Value> = app["windows"].as_array().into_iter().flatten().filter(|w| keep_all || on_it(w)).cloned().collect();
        let pinned = app["pinned"].as_bool() == Some(true) && (spread == 0 || main);
        (pinned || !windows.is_empty()).then(|| {
            let mut app = app.clone();
            app["windows"] = Value::Array(windows);
            app
        })
    });
    Value::Array(apps.collect())
}

// A window maximized or full screen on this display, not minimized
// (taskbar/win/buttons.rs fills_display), whichever taskbar has its button: a clear
// strip here fills in then, as Mica or solid (taskbarClearWhen), as hers
// does on hers (island.ts isFilled).
pub fn fills(all: &Value, mon: Mon) -> bool {
    all.as_array().into_iter().flatten().flat_map(|a| a["windows"].as_array().into_iter().flatten()).any(|w| {
        w["fills"].as_bool() == Some(true)
            && w["min"].as_bool() != Some(true)
            && w["mon"].as_array().is_some_and(|m| m.iter().filter_map(Value::as_i64).map(|v| v as i32).eq([mon.0, mon.1, mon.2, mon.3]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn buttons_by_windows_own_setting() {
        let main = (0, 0, 2560, 1440);
        let other = (2560, -150, 1829, 1143);
        let all = json!([
            { "app": "chrome", "pinned": true, "windows": [{ "id": 1, "mon": [0, 0, 2560, 1440] }, { "id": 2, "mon": [2560, -150, 1829, 1143] }] },
            { "app": "notes", "pinned": true, "windows": [] },
            { "app": "code", "pinned": false, "windows": [{ "id": 3, "mon": [2560, -150, 1829, 1143] }] },
        ]);
        let ids = |v: &Value| -> Vec<(String, Vec<i64>)> {
            v.as_array().unwrap().iter().map(|a| (a["app"].as_str().unwrap().to_string(), a["windows"].as_array().unwrap().iter().map(|w| w["id"].as_i64().unwrap()).collect())).collect()
        };
        // All taskbars (0): every one everywhere.
        assert_eq!(ids(&buttons_for(&all, other, false, 0)).len(), 3);
        // The main one and where open (1): the main all; the other its own, no pinned ones without a window there.
        assert_eq!(ids(&buttons_for(&all, main, true, 1)), ids(&all));
        assert_eq!(ids(&buttons_for(&all, other, false, 1)), vec![("chrome".to_string(), vec![2]), ("code".to_string(), vec![3])]);
        // Only where open (2): the main its own and the pinned; the other its own.
        assert_eq!(ids(&buttons_for(&all, main, true, 2)), vec![("chrome".to_string(), vec![1]), ("notes".to_string(), vec![])]);
        assert_eq!(ids(&buttons_for(&all, other, false, 2)), vec![("chrome".to_string(), vec![2]), ("code".to_string(), vec![3])]);
    }

    #[test]
    fn a_strip_fills_in_for_a_window_over_its_own_display() {
        let main = (0, 0, 2560, 1440);
        let other = (2560, -149, 2560, 1600);
        let all = |windows: Value| json!([{ "app": "chrome", "pinned": true, "windows": windows }]);
        // Maximized on the other display: that one fills in, the main one not.
        let maxed = all(json!([{ "id": 1, "fills": true, "min": false, "mon": [2560, -149, 2560, 1600] }]));
        assert!(fills(&maxed, other));
        assert!(!fills(&maxed, main));
        // Minimized, or only restored there: neither.
        assert!(!fills(&all(json!([{ "id": 1, "fills": true, "min": true, "mon": [2560, -149, 2560, 1600] }])), other));
        assert!(!fills(&all(json!([{ "id": 1, "fills": false, "min": false, "mon": [2560, -149, 2560, 1600] }])), other));
        // No windows at all (her taskbar not up yet).
        assert!(!fills(&Value::Null, other));
    }

    #[test]
    fn the_list_against_the_strip_over_its_button() {
        // A display right of the main one, 150% (its strip 72 px thick).
        let mon = (2560, 0, 1920, 1080);
        let bottom = (2560, 1008, 1920, 72);
        let button = (3400, 1014, 66, 60);
        // Along the bottom: on the strip, centred on the button.
        assert_eq!(pop_rect(Edge::Bottom, bottom, mon, button, (400, 300)), (3233, 708, 400, 300));
        // Near the display's ends: kept on it.
        assert_eq!(pop_rect(Edge::Bottom, bottom, mon, (2570, 1014, 66, 60), (400, 300)), (2560, 708, 400, 300));
        assert_eq!(pop_rect(Edge::Bottom, bottom, mon, (4400, 1014, 66, 60), (400, 300)), (4080, 708, 400, 300));
        // Along the top: under it.
        assert_eq!(pop_rect(Edge::Top, (2560, 0, 1920, 72), mon, (3400, 6, 66, 60), (400, 300)), (3233, 72, 400, 300));
        // Along a side: beside it, centred on the button up and down.
        assert_eq!(pop_rect(Edge::Left, (2560, 0, 72, 1080), mon, (2566, 500, 60, 66), (300, 200)), (2632, 433, 300, 200));
        assert_eq!(pop_rect(Edge::Right, (4408, 0, 72, 1080), mon, (4414, 500, 60, 66), (300, 200)), (4108, 433, 300, 200));
    }

    #[test]
    fn the_dock_in_the_middle_of_the_foot() {
        // 1920 x 1080 at 125%: its window the band along the foot, 60 px high.
        let mon = (0, 0, 1920, 1080);
        assert_eq!(dock_band(mon, 1.25), (0, 1020, 1920, 60));
        assert_eq!(dock_band((-1920, 0, 1920, 1080), 1.0), (-1920, 1032, 1920, 48));
        // Its glass before its page says: 55 px high, 3 off the foot (2 at
        // 125%, rounded), as wide as asked.
        assert_eq!(dock_rect(mon, 1.25, 500.0), (710, 1022, 500, 55));
        // Never narrower than high, never wider than the display.
        assert_eq!(dock_rect(mon, 1.25, 10.0), (932, 1022, 55, 55));
        assert_eq!(dock_rect(mon, 1.25, 5000.0), (0, 1022, 1920, 55));
        // A display left of the main one.
        assert_eq!(dock_rect((-1920, 0, 1920, 1080), 1.0, 400.0), (-1160, 1034, 400, 44));
        // Where its page says its glass is, on the screen: whole pixels
        // round it (its plate inside: backplate.rs on_screen).
        assert_eq!(outward((0, 1020), 1.25, (568.2, 2.0, 400.4, 44.0)), (710, 1022, 501, 56));
    }

    #[test]
    fn the_dock_starts_with_a_maximized_window() {
        let mon = (0, 0, 1920, 1080);
        let rect = dock_rect(mon, 1.0, 500.0);
        let t = Instant::now();
        let mut s = Stow::default();
        let away = (100, 100);
        let icon = (960, 1050);
        let edge = (960, 1079);
        let look = |s: &mut Stow, cursor, ms| {
            let down = stow_look(s, rect, mon, 1.0, cursor, false, t + Duration::from_millis(ms), || false);
            s.changes(down, cursor == icon || cursor == edge)
        };
        // The window reaches the dock between show and its first frame (#154).
        assert_eq!(look(&mut s, away, 0), (None, None));
        s.under = true;
        assert_eq!(look(&mut s, away, 30), (None, None));
        s.page = DockPage::Refresh;
        assert_eq!(look(&mut s, away, 50), (Some(true), Some(true)));
        assert_eq!(look(&mut s, icon, 80), (None, None));
        // Called up, it takes clicks on its glass at once, nowhere else.
        assert_eq!(look(&mut s, edge, 100), (None, None));
        assert_eq!(look(&mut s, edge, 250), (Some(false), Some(false)));
        assert_eq!(look(&mut s, away, 280), (None, Some(true)));
        assert_eq!(look(&mut s, icon, 310), (None, Some(false)));
    }

    #[test]
    fn the_dock_with_room_is_clickable_as_it_comes_up_and_back() {
        let mut s = Stow { under: true, ..Stow::default() };
        let mon = (0, 0, 1920, 1080);
        let rect = dock_rect(mon, 1.0, 500.0);
        for _ in 0..2 {
            // Its first frame, then back from full screen, the pointer on it.
            s.page = DockPage::Refresh;
            let down = stow_look(&mut s, rect, mon, 1.0, (960, 1050), true, Instant::now(), || false);
            assert_eq!(s.changes(down, true), (Some(false), Some(false)));
            assert_eq!(s.changes(down, true), (None, None));
        }
    }

    #[test]
    fn the_dock_steps_aside_and_is_called_back() {
        let mon = (0, 0, 1920, 1080);
        let rect = (710, 1020, 500, 60);
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut s = Stow::default();
        // No window touching it: up, wherever the pointer is.
        assert!(!stow_look(&mut s, rect, mon, 1.25, (100, 100), false, t, || false));
        // One touching it, the pointer elsewhere: down.
        s.under = true;
        assert!(stow_look(&mut s, rect, mon, 1.25, (100, 100), false, t, || false));
        s.stowed = true;
        // Kept up (its list open, Start, a window flashing): up.
        assert!(!stow_look(&mut s, rect, mon, 1.25, (100, 100), true, t, || false));
        // At the foot, anywhere along it: up once it has rested there 150 ms.
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, t, || false));
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(100), || false));
        assert!(!stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(160), || false));
        s.stowed = false;
        // Still at the foot, away from it along there: up, however long.
        assert!(!stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(2000), || false));
        // The gap under its glass is its own.
        assert!(!stow_look(&mut s, rect, mon, 1.25, (900, 1078), false, ms(2100), || false));
        // Then on it, or near it: up; off it, down 600 ms after.
        assert!(!stow_look(&mut s, rect, mon, 1.25, (900, 1040), false, ms(2200), || false));
        assert!(!stow_look(&mut s, rect, mon, 1.25, (900, 1010), false, ms(2300), || false));
        assert!(!stow_look(&mut s, rect, mon, 1.25, (900, 500), false, ms(2400), || false));
        assert!(stow_look(&mut s, rect, mon, 1.25, (900, 500), false, ms(3050), || false));
        s.stowed = true;
        // A button held at the foot (a window dragged down): not called up.
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(4000), || true));
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(5000), || false));
        // Off the foot, the press forgotten: called up again by resting there.
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 900), false, ms(5100), || false));
        assert!(stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(5200), || false));
        assert!(!stow_look(&mut s, rect, mon, 1.25, (300, 1079), false, ms(5400), || false));
    }

    #[test]
    fn how_many_wait_and_for_what() {
        assert_eq!(waiting(&json!([])), Value::Null);
        assert_eq!(waiting(&json!([{ "kind": "permission" }, { "kind": "question" }])), json!({ "n": 2, "kind": "approve" }));
        assert_eq!(waiting(&json!([{ "kind": "plan" }])), json!({ "n": 1, "kind": "approve" }));
        assert_eq!(waiting(&json!([{ "kind": "question" }, { "kind": "permission" }])), json!({ "n": 2, "kind": "answer" }));
    }
}
