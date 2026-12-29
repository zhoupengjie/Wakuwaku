//! Her place on the desktop, including the space she leaves for her words.
use std::time::{Duration, Instant};

use crate::pointer::ClickThrough;

// Window size at scale 1: room for the bubble above a 192x208 cell, and
// wide enough that the bubble says something before it has to cut it short.
const BASE_W: f64 = 360.0;
const BASE_H: f64 = 320.0;
pub const CELL_H: f64 = 208.0;
// Flying back into the island, from wherever she is.
const FLY_MS: f64 = 380.0;
// Room under her feet (logical) for the hint while she is carried out of
// her home: a double-click sends her back (pet.ts, style.css #her-hint).
const HINT_H: f64 = 30.0;

pub struct Drag {
    // The cursor's offset in the window.
    pub dx: i32,
    pub dy: i32,
    pub x: i32,
    pub y: i32,
    pub x0: i32,
    pub y0: i32,
    pub moved: bool,
    // Pulled out of the island: the button is the island's, she takes no mouse.
    pub carried: bool,
}

#[derive(Default)]
pub struct Win {
    pub pos: (i32, i32),
    pub size: (i32, i32),
    pub sf: f64,
    pub ready: bool,
    pub shown: bool,
    pub ct: ClickThrough,
    pub drag: Option<Drag>,
    pub walk_gen: u64,
    pub walking: bool,
    pub flying: bool,
    pub last_click: Option<Instant>,
    // The session she was showing when the pointer came over her (seeing it
    // sends it to rest), and when: a click on her goes to its window.
    pub click_goes: Option<(String, Instant)>,
    // Watching the button while the pointer is on her (see poll).
    pub watching: bool,
    pub was_down: bool,
    // The pointer is on her herself, not on what is over her head.
    pub on_her: bool,
    // The room (logical) over her head for what is there, as the page
    // measured it: her words, her list, a prompt panel (pet.ts room).
    pub panel: Option<(f64, f64)>,
    // How far she sits right of the window's centre: when the screen edge
    // stops the grown window from centring on her, she shifts so she stays put.
    pub shift: i32,
    // Where the window was before the room over her head grew it, to go back
    // to exactly; and where she stood (her middle, her feet) as it was last
    // grown: moved since, she goes back to where she is instead.
    pub parked: Option<((i32, i32), (i32, i32))>,
    // Room under her feet (physical) while she is carried out: the hint.
    pub below: i32,
}

impl Win {
    pub fn sf(&self) -> f64 {
        if self.sf > 0.0 { self.sf } else { 1.0 }
    }

    pub fn base_size(&self, scale: f64) -> (i32, i32) {
        ((BASE_W * scale * self.sf()).round() as i32, (BASE_H * scale * self.sf()).round() as i32)
    }

    // The window now: taller, and wider, should what is over her head need
    // more room than her own window has above her; taller by the room under
    // her while she is carried out (below).
    pub fn size_for(&self, scale: f64) -> (i32, i32) {
        let base = self.base_size(scale);
        let (w, h) = match self.panel {
            Some((w, h)) => (base.0.max((w * self.sf()).ceil() as i32), base.1.max(((CELL_H * scale + h) * self.sf()).ceil() as i32)),
            None => base,
        };
        (w, h + self.below)
    }

    // Her middle and her feet on the screen.
    pub fn feet(&self) -> (i32, i32) {
        (self.pos.0 + self.size.0 / 2 + self.shift, self.pos.1 + self.size.1 - self.below)
    }

    // Room under her feet for the hint, or none: the window grows or
    // shrinks at its bottom, she where she is.
    pub fn hint(&mut self, on: bool, scale: f64) {
        self.below = if on { (HINT_H * self.sf()).round() as i32 } else { 0 };
        self.size = self.size_for(scale);
    }

    // The room over her head as measured (set_panel): the window's size and
    // place for it, kept on screen by clamp, she staying put. False when
    // nothing changes.
    pub fn make_room(&mut self, measured: Option<(f64, f64)>, scale: f64, clamp: impl Fn((i32, i32), (i32, i32)) -> (i32, i32)) -> bool {
        if self.panel == measured {
            return false;
        }
        let old = self.pos;
        let (pet_x, pet_bottom) = self.feet();
        // Where to go back to once nothing is over her head: where she was
        // before it came, unless she has been moved since (dragged, a walk:
        // her words are up all through a turn); then where she is now.
        let parked = match self.parked.take() {
            Some((back, at)) if at == (pet_x, pet_bottom) => Some(back),
            _ if self.panel.is_none() => Some(old),
            _ => None,
        };
        self.panel = measured;
        self.size = self.size_for(scale);
        match (measured, parked) {
            (None, Some(back)) => {
                self.pos = back;
                self.shift = 0;
            }
            (panel, back) => {
                let want_x = pet_x - self.size.0 / 2;
                let p = clamp((want_x, pet_bottom + self.below - self.size.1), self.size);
                self.pos = p;
                self.shift = if panel.is_some() { want_x - p.0 } else { 0 };
                if panel.is_some() {
                    let base = self.base_size(scale);
                    let back = back.unwrap_or((pet_x - base.0 / 2, pet_bottom - base.1));
                    self.parked = Some((back, self.feet()));
                }
            }
        }
        true
    }

    // Her middle on the screen, for the island to reach for.
    pub fn her_point(&self, scale: f64) -> (i32, i32) {
        let (x, y) = self.feet();
        (x, y - (CELL_H * scale * self.sf() / 2.0).round() as i32)
    }
}

// Where she is now along her flight, and whether she has landed.
pub fn flight(start: (i32, i32), end: (i32, i32), elapsed: Duration) -> ((i32, i32), bool) {
    let t = (elapsed.as_secs_f64() * 1000.0 / FLY_MS).min(1.0);
    let k = t * t;
    let point = (start.0 + ((end.0 - start.0) as f64 * k) as i32, start.1 + ((end.1 - start.1) as f64 * k) as i32);
    (point, t >= 1.0)
}

pub fn walk_step(start: i32, target: i32, elapsed: Duration, ms: f64) -> (i32, bool) {
    let t = (elapsed.as_secs_f64() * 1000.0 / ms.max(1.0)).min(1.0);
    (start + ((target - start) as f64 * t).round() as i32, t >= 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A 2560×1380 work area, at 125% as on the user's screen.
    fn clamp(p: (i32, i32), size: (i32, i32)) -> (i32, i32) {
        (p.0.max(0).min(2560 - size.0), p.1.max(0).min(1380 - size.1))
    }

    fn feet(w: &Win) -> (i32, i32) {
        w.feet()
    }

    fn standing(at: (i32, i32)) -> Win {
        let mut w = Win { sf: 1.25, ..Win::default() };
        w.size = w.base_size(0.75);
        w.pos = at;
        w
    }

    #[test]
    fn room_over_her_head_grows_her_window_and_she_stays_put() {
        let mut w = standing((1700, 900));
        let (start, stood) = (w.pos, feet(&w));
        // Her words fit in the room her window has above her: no bigger.
        assert!(w.make_room(Some((200.0, 40.0)), 0.75, clamp));
        assert_eq!((w.pos, w.size), (start, w.base_size(0.75)));
        // A prompt: taller and wider, she where she was.
        assert!(w.make_room(Some((340.0, 220.0)), 0.75, clamp));
        assert!(w.size.0 > 338 && w.size.1 > 300, "{:?}", w.size);
        assert_eq!(feet(&w), stood);
        // Gone: back exactly.
        assert!(w.make_room(None, 0.75, clamp));
        assert_eq!((w.pos, w.size), (start, w.base_size(0.75)));
        assert!(!w.make_room(None, 0.75, clamp));
    }

    #[test]
    fn moved_while_her_words_are_up_she_stays_where_she_was_moved_to() {
        let mut w = standing((1700, 900));
        w.make_room(Some((340.0, 220.0)), 0.75, clamp);
        // Dragged 400 px left and 100 up meanwhile.
        w.pos = (w.pos.0 - 400, w.pos.1 - 100);
        let stood = feet(&w);
        w.make_room(Some((300.0, 60.0)), 0.75, clamp);
        assert_eq!(feet(&w), stood);
        w.make_room(None, 0.75, clamp);
        assert_eq!((feet(&w), w.size), (stood, w.base_size(0.75)));
    }

    #[test]
    fn with_no_room_above_her_she_steps_down_for_it_and_back_up_after() {
        let mut w = standing((1700, 10));
        let (start, stood) = (w.pos, feet(&w));
        w.make_room(Some((340.0, 220.0)), 0.75, clamp);
        assert_eq!(w.pos.1, 0);
        assert!(feet(&w).1 > stood.1);
        w.make_room(None, 0.75, clamp);
        assert_eq!(w.pos, start);
    }

    #[test]
    fn carried_out_the_room_for_the_hint_is_under_her_feet() {
        let mut w = standing((1700, 900));
        let stood = feet(&w);
        w.hint(true, 0.75);
        assert_eq!((feet(&w), w.size.1), (stood, w.base_size(0.75).1 + 38));
        // A prompt comes meanwhile: over her head, she where she was.
        w.make_room(Some((340.0, 220.0)), 0.75, clamp);
        assert_eq!(feet(&w), stood);
        // Let go, then the prompt answered: all back as it was.
        w.hint(false, 0.75);
        assert_eq!(feet(&w), stood);
        w.make_room(None, 0.75, clamp);
        assert_eq!((w.pos, w.size), ((1700, 900), w.base_size(0.75)));
    }

    #[test]
    fn flight_accelerates_but_a_walk_keeps_its_pace() {
        let from = (-180, 0);
        let to = (60, 40);
        let half = Duration::from_millis(190);
        let late = Duration::from_millis(500);
        assert_eq!(flight(from, to, Duration::ZERO), (from, false));
        assert_eq!(flight(from, to, half), ((-120, 10), false));
        assert_eq!(flight(from, to, late), (to, true));
        assert_eq!(walk_step(from.0, to.0, half, 380.0), (-60, false));
        assert_eq!(walk_step(to.0, from.0, late, 380.0), (from.0, true));
    }
}
