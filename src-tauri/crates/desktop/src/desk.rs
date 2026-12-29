//! How desktop cards sit on a display and when they take the pointer.
use serde_json::Value;
use crate::bars::Mon;

// An entry on a display: its own, and on the main display one whose display
// is not there (deskgrid.ts shownHere).
pub fn shown_on(e: &Value, key: &str, primary: bool, keys: &[&str]) -> bool {
    match e["d"].as_str() {
        Some(d) => d == key || (primary && !keys.contains(&d)),
        None => primary,
    }
}

// Whether an entry shows a widget: put there by itself, or its plugin's;
// alone or in a stack.
pub fn entry_shows(e: &Value, id: &str, owner: Option<&str>) -> bool {
    let shows = |m: &Value| match (m["type"].as_str(), m["of"].as_str()) {
        (Some("widget"), Some(of)) => of == id,
        (Some("plugin"), Some(of)) => Some(of) == owner,
        _ => false,
    };
    shows(e) || e["items"].as_array().is_some_and(|items| items.iter().any(shows))
}

// The same, as it shows: big, medium or large only; a board's tiles each at
// their own size, none while it is folded (its title bar alone).
pub fn entry_shows_at(e: &Value, id: &str, owner: Option<&str>, big: bool) -> bool {
    let big_enough = |size: &Value| !big || matches!(size.as_str(), Some("m" | "l"));
    if e["type"] == "board" {
        return e["folded"] != true && e["items"].as_array().is_some_and(|tiles| tiles.iter().any(|t| big_enough(&t["size"]) && entry_shows(t, id, owner)));
    }
    big_enough(&e["size"]) && entry_shows(e, id, owner)
}

// Its window: the display but for its last row of pixels. A window the
// display's own size, coming or going, is a program full screen to
// Explorer: its taskbar came out again and set the work area to the whole
// display, every maximized window laid out twice as hers set it back, the
// whole screen flashing as a widget was dragged to a desktop with nothing
// on it (its window made for the drag, then let go: the user, 2026-11-04).
// Its place is the display's corner, so its page's px are the display's.
pub fn window_rect(mon: Mon) -> Mon {
    (mon.0, mon.1, mon.2, (mon.3 - 1).max(1))
}

// Whether a point (the page's px) is in a rounded rect, its corners round.
pub fn in_shape(x: f64, y: f64, s: &[f64; 5], margin: f64) -> bool {
    let [sx, sy, w, h, r] = *s;
    let (l, t, rr, b) = (sx - margin, sy - margin, sx + w + margin, sy + h + margin);
    if x < l || x > rr || y < t || y > b {
        return false;
    }
    let r = (r + margin).min(w / 2.0 + margin).min(h / 2.0 + margin).max(0.0);
    let cx = x.clamp(l + r, rr - r);
    let cy = y.clamp(t + r, b - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

// How soon the pointer's look is wanted (ms); None: not at all, the check
// stopped (the design session, 2026-10-16): nobody about, no widget on the
// display the pointer is on, or that desktop covered (a window maximized or
// full screen over it). On a display with widgets every 250 ms; within 40 px
// of one, or in the taskbar's strip (the display less its work area), every
// 100 ms, so that a quick move onto one is caught (the VM, 2026-10-16: from
// the taskbar 1 in 4 at 250 ms, 6 in 6 at 100 ms). Some picked with Ctrl,
// as near one (a press off them is looked for). Ctrl held over that desktop,
// every 40 ms (CTRL_MS): Ctrl let go, the mouse let go soon after; the Ctrl
// going down is caught at once by its key (imp: a keyboard hook wakes the
// pointer's loop), so with Ctrl up nothing is looked at more than before,
// but while one of her own windows has the keyboard, when the hook hears
// nothing (poll): then 40 ms too.
pub fn pace(on_widgets: bool, seen: bool, quiet: bool, near: bool, in_strip: bool, ctrl: bool) -> Option<u64> {
    if quiet || !on_widgets || !seen {
        return None;
    }
    Some(if ctrl {
        CTRL_MS
    } else if near || in_strip {
        100
    } else {
        250
    })
}
pub const CTRL_MS: u64 = 40;

// Whether the pointer is looked at at all: someone about, and a desktop
// window there.
pub fn looks_wanted(quiet: bool, desks: usize) -> bool {
    !quiet && desks > 0
}

// What a stopped check gives the pointer's loop: never sooner than her own looks.
pub const IDLE_MS: u64 = 60_000;

pub fn contains(r: Mon, (x, y): (i32, i32)) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

// Whether a point of a desktop's page is on one of its icons (their rects).
pub fn on_icon(icons: &[[f64; 4]], x: f64, y: f64) -> bool {
    icons.iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
}

// The layout with these entries in (in their places, new ones after) and those gone out.
pub fn merge(old: &[Value], given: Vec<Value>, gone: &[String]) -> Value {
    let mut given: Vec<Option<Value>> = given.into_iter().map(Some).collect();
    let mut out = Vec::new();
    for e in old {
        let id = e["id"].as_str().unwrap_or("");
        if gone.iter().any(|g| g == id) {
            continue;
        }
        match given.iter_mut().find(|g| g.as_ref().is_some_and(|g| g["id"] == e["id"])) {
            Some(g) => out.push(g.take().unwrap()),
            None => out.push(e.clone()),
        }
    }
    out.extend(given.into_iter().flatten());
    Value::Array(out)
}

// The icons' rects (x, y, w, h: the screen's px) that lie on a display, in
// its window's px (deskgrid.ts takes them as blocks to keep clear of).
pub fn blocks_on(rects: &[(i32, i32, i32, i32)], mon: Mon, sf: f64) -> Vec<[f64; 4]> {
    rects
        .iter()
        .filter(|&&(x, y, w, h)| x + w > mon.0 && x < mon.0 + mon.2 && y + h > mon.1 && y < mon.1 + mon.3)
        .map(|&(x, y, w, h)| [(x - mon.0) as f64 / sf, (y - mon.1) as f64 / sf, w as f64 / sf, h as f64 / sf])
        .collect()
}

// FNV-1a over the name, 48 bits of it.
pub fn short_key(id: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.to_ascii_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("d{:012x}", h & 0xFFFF_FFFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn its_window_is_never_the_displays_own_size() {
        // From the display's corner, its row of pixels at the foot left out:
        // Explorer takes no program full screen for it.
        assert_eq!(window_rect((0, 0, 2560, 1440)), (0, 0, 2560, 1439));
        assert_eq!(window_rect((-1920, 200, 1920, 1080)), (-1920, 200, 1920, 1079));
    }

    #[test]
    fn the_pointers_look_stops_where_nothing_can_be_caught() {
        // Nobody about, no widget on the pointer's display, that desktop covered: none.
        assert_eq!(pace(true, true, true, true, true, false), None);
        assert_eq!(pace(false, true, false, true, true, false), None);
        assert_eq!(pace(true, false, false, true, true, false), None);
        // On a display with widgets: 250 ms; near one or in the taskbar's strip: 100 ms.
        assert_eq!(pace(true, true, false, false, false, false), Some(250));
        assert_eq!(pace(true, true, false, true, false, false), Some(100));
        assert_eq!(pace(true, true, false, false, true, false), Some(100));
        // Ctrl held over it: 40 ms (a press picks widgets); Ctrl or not, none where none is wanted.
        assert_eq!(pace(true, true, false, false, false, true), Some(40));
        assert_eq!(pace(true, false, false, false, false, true), None);
        assert_eq!(pace(true, true, true, false, false, true), None);
        assert!(IDLE_MS > 1000);
        assert!(contains((0, 0, 10, 10), (9, 0)) && !contains((0, 0, 10, 10), (10, 0)) && !contains((-1920, 0, 1920, 1080), (0, 5)));
    }

    // The icons on a display, in its window's px: as the test VM's list drew
    // them (its left display at 175 %, at -1920; the main one at 125 %).
    #[test]
    fn icons_on_a_display_as_drawn() {
        let left: Mon = (-1920, 0, 1920, 1080);
        let drawn = [(-360, 530, 130, 147), (1209, 5, 92, 107), (-30, 100, 60, 60)];
        let got = blocks_on(&drawn, left, 1.75);
        // The one with two lines whole (the place the view gave: -337, 527, 93 x 125, short of its label by 25 px).
        assert_eq!(got.len(), 2);
        let [x, y, w, h] = got[0];
        assert!((x - 1560.0 / 1.75).abs() < 1e-9 && (y - 530.0 / 1.75).abs() < 1e-9 && (w - 130.0 / 1.75).abs() < 1e-9 && (h - 84.0).abs() < 1e-9, "{got:?}");
        // One across the displays' edge: on both, each its part in its own px.
        assert_eq!(got[1][0], 1890.0 / 1.75);
        let main: Mon = (0, 0, 2560, 1440);
        let on_main = blocks_on(&drawn, main, 1.25);
        assert_eq!(on_main.len(), 2);
        assert_eq!(on_main[0], [1209.0 / 1.25, 4.0, 92.0 / 1.25, 107.0 / 1.25]);
    }

    // What a board shows: its tiles at their own sizes; nothing while folded.
    #[test]
    fn what_a_board_shows() {
        let tiles = json!([{ "type": "widget", "of": "monitor", "size": "m", "at": [0, 0] }, { "type": "plugin", "of": "stock", "size": "s", "at": [4, 0] }]);
        let board = json!({ "id": "wb", "type": "board", "items": tiles });
        assert!(entry_shows_at(&board, "monitor", None, true));
        assert!(entry_shows_at(&board, "stock-aapl", Some("stock"), false));
        assert!(!entry_shows_at(&board, "stock-aapl", Some("stock"), true));
        assert!(!entry_shows_at(&board, "weather", None, false));
        let folded = json!({ "id": "wb", "type": "board", "folded": true, "items": tiles });
        assert!(!entry_shows_at(&folded, "monitor", None, false));
        let alone = json!({ "id": "wa", "type": "widget", "of": "monitor", "size": "s" });
        assert!(entry_shows_at(&alone, "monitor", None, false));
        assert!(!entry_shows_at(&alone, "monitor", None, true));
    }

    // Ctrl over an icon is Explorer's: a point on one of their rects (the
    // page's px, as desk_icons reads them), its right and lower edges out.
    #[test]
    fn a_point_on_an_icon() {
        let icons = [[10.0, 20.0, 74.0, 84.0], [10.0, 110.0, 74.0, 84.0]];
        assert!(on_icon(&icons, 10.0, 20.0) && on_icon(&icons, 83.9, 103.9) && on_icon(&icons, 40.0, 150.0));
        assert!(!on_icon(&icons, 84.0, 50.0) && !on_icon(&icons, 40.0, 105.0) && !on_icon(&icons, 9.0, 50.0));
        assert!(!on_icon(&[], 40.0, 50.0));
    }

    #[test]
    fn a_point_in_a_rounded_rect() {
        let s = [100.0, 100.0, 156.0, 156.0, 22.0];
        assert!(in_shape(178.0, 178.0, &s, 0.0));
        assert!(in_shape(100.0, 178.0, &s, 0.0));
        // Its corner cut round: the rect's corner is out, a little in is in.
        assert!(!in_shape(101.0, 101.0, &s, 0.0));
        assert!(in_shape(108.0, 108.0, &s, 0.0));
        assert!(!in_shape(99.0, 178.0, &s, 0.0));
        assert!(!in_shape(300.0, 178.0, &s, 0.0));
        // Near: within the margin round it.
        assert!(in_shape(80.0, 178.0, &s, 40.0));
        assert!(!in_shape(50.0, 178.0, &s, 40.0));
    }

    #[test]
    fn a_layout_merged_with_what_one_page_changed() {
        let old = vec![json!({ "id": "wa", "size": "s" }), json!({ "id": "wb", "size": "s" }), json!({ "id": "wc", "size": "s" })];
        let merged = merge(&old, vec![json!({ "id": "wb", "size": "m" }), json!({ "id": "wd", "size": "l" })], &["wa".to_string()]);
        assert_eq!(merged, json!([{ "id": "wb", "size": "m" }, { "id": "wc", "size": "s" }, { "id": "wd", "size": "l" }]));
        assert_eq!(merge(&old, vec![], &[]), Value::Array(old.clone()));
    }

    #[test]
    fn a_displays_key_is_short_and_steady() {
        let a = short_key(r"\\?\DISPLAY#DELA0D3#5&2f1c3b0a&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}");
        assert_eq!(a.len(), 13);
        assert!(a.starts_with('d') && a[1..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a, short_key(r"\\?\display#dela0d3#5&2f1c3b0a&0&uid4352#{E6F07B5F-EE97-4A90-B076-33F57BF4EAA7}"));
        assert_ne!(a, short_key(r"\\.\DISPLAY2"));
    }

    #[test]
    fn a_disconnected_displays_cards_return_to_the_primary() {
        let entry = json!({ "d": "second" });
        assert!(shown_on(&entry, "second", false, &["main", "second"]));
        assert!(!shown_on(&entry, "main", true, &["main", "second"]));
        assert!(shown_on(&entry, "main", true, &["main"]));
        assert!(!shown_on(&entry, "third", false, &["main", "third"]));
    }
}
