//! The room left for her capsule between the Start button, apps and tray.
use crate::island::Side;

// Physical px: x and w along the strip.
pub type Span = (i32, i32);
// Physical px: x, y, w, h.
pub type Rect = (i32, i32, i32, i32);

// The capsule's room off the stretch's end (logical px): the flow light's
// ring runs 3 px outside it (style.css #flow), and the island keeps 8 px
// off its window's edge (island.ts TOP, midLeft).
pub const MARGIN: f64 = 8.0;
// The closed capsule before its page has said its size (island.ts WIDTHS normal, 36 high).
pub const CAPSULE: (f64, f64) = (300.0, 36.0);
// The narrowest the page lays the closed capsule (island.ts WIDTHS narrow),
// and its round capsule with her portrait alone (island.ts TIGHT_W), logical.
pub const NARROW: f64 = 240.0;
pub const TIGHT: f64 = 36.0;

// The free stretches of a bar (x, w) once what is on it (taken: x, w each,
// in any order, overlapping or not) is left out, left to right; none
// shorter than `least`, and nothing outside the bar.
pub fn gaps(bar: Span, taken: &[Span], least: i32) -> Vec<Span> {
    let (left, right) = (bar.0, bar.0 + bar.1);
    let mut used: Vec<(i32, i32)> = taken.iter().filter(|t| t.1 > 0).map(|t| (t.0.max(left), (t.0 + t.1).min(right))).filter(|(a, b)| b > a).collect();
    used.sort_unstable();
    let mut out = Vec::new();
    let mut at = left;
    for (a, b) in used {
        if a - at >= least.max(1) {
            out.push((at, a - at));
        }
        at = at.max(b);
    }
    if right - at >= least.max(1) {
        out.push((at, right - at));
    }
    out
}

// The stretch her capsule goes in, by where it is set to sit (islandPos):
// at the left, the first (the strip's left end, or past Start where Start
// is at the left); at the right, the last (just before the tray, as
// TrafficMonitor's place is); the middle (kept from the top of the screen)
// is the right. None with no gap at all.
pub fn pick(gaps: &[Span], side: Side) -> Option<Span> {
    match side {
        Side::Left => gaps.first().copied(),
        Side::Right | Side::Center => gaps.last().copied(),
    }
}

// Where a capsule `width` wide lies in a stretch, by the side: at its start
// (the left), or at its end, against the tray (the right), `margin` off the
// stretch's end.
pub fn place_in(gap: Span, side: Side, width: i32, margin: i32) -> i32 {
    match side {
        Side::Left => gap.0 + margin,
        Side::Right | Side::Center => gap.0 + gap.1 - margin - width,
    }
}

// Whether a capsule `width` wide fits a stretch with its margins.
pub fn fits(gap: Span, width: i32, margin: i32) -> bool {
    width > 0 && width + 2 * margin <= gap.1
}

// The capsule's width in a stretch as its page will lay it there, told the
// room (anchor.ts capsuleWidth): as wide as it is now while that fits; else
// the narrowest (`narrow`, never wider than it is); else her portrait alone
// (`tight`); none with not even that fitting. Laid at that width at once, so
// a capsule set to a stretch too short for it as it is (the right, just
// left of the tray, 363 px here for a capsule 375 wide) is not taken for one
// that does not fit at all, the island's window put in the screen's corner
// over the tray meanwhile, till its page had narrowed it (the user,
// 2026-11-08: 点右侧，第一次，直接会在任务栏的最右边，而不是在托盘图标的左边).
pub fn width_in(gap: Span, width: i32, narrow: i32, tight: i32, margin: i32) -> Option<i32> {
    [width, narrow.min(width), tight].into_iter().find(|&w| fits(gap, w, margin))
}

// Where two rects (x, y, w, h) meet; none where they do not.
pub fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (left, top) = (a.0.max(b.0), a.1.max(b.1));
    let (right, bottom) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (right > left && bottom > top).then_some((left, top, right - left, bottom - top))
}

// Her capsule as it lies now (physical), for the island: the capsule's rect
// (none: no room for it, or not in the taskbar), the room the page is told
// (physical px, 0 none) and whether the island is in the taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Laid {
    pub cap: Option<Rect>,
    pub room: i32,
    pub embedded: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Windows 11 26200 at 125%, as embed_spike.rs saw it: Start from 1004,
    // the programs' buttons to 1555, the tray from 1898 on a 2560 strip.
    const BAR: Span = (0, 2560);
    const TAKEN: [Span; 4] = [(1004, 60), (1064, 491), (1898, 662), (1200, 50)];

    #[test]
    fn the_free_stretches_between_the_buttons_and_the_tray() {
        // Left of Start, between the buttons and the tray; nothing past the
        // tray, which reaches the strip's end; a button inside another
        // (overlapping) counted once.
        assert_eq!(gaps(BAR, &TAKEN, 16), vec![(0, 1004), (1555, 343)]);
        // Nothing taken: the whole strip; everything taken: none.
        assert_eq!(gaps(BAR, &[], 16), vec![(0, 2560)]);
        assert_eq!(gaps(BAR, &[(0, 2560)], 16), Vec::<Span>::new());
        // A stretch too short to count is left out; what lies off the strip is cut to it.
        assert_eq!(gaps(BAR, &[(0, 1000), (1010, 1550)], 16), Vec::<Span>::new());
        assert_eq!(gaps((100, 1000), &[(-50, 200), (1050, 200)], 16), vec![(150, 900)]);
    }

    #[test]
    fn the_stretch_by_where_the_island_sits() {
        let free = gaps(BAR, &TAKEN, 16);
        // The left: the strip's left end; the right (and the middle, kept
        // from the top of the screen): before the tray.
        assert_eq!(pick(&free, Side::Left), Some((0, 1004)));
        assert_eq!(pick(&free, Side::Right), Some((1555, 343)));
        assert_eq!(pick(&free, Side::Center), Some((1555, 343)));
        // Buttons at the left (taskbarAlign left): the first gap is between them and the tray.
        let left_aligned = gaps(BAR, &[(0, 600), (1898, 662)], 16);
        assert_eq!(pick(&left_aligned, Side::Left), Some((600, 1298)));
        assert_eq!(pick(&[], Side::Center), None);
    }

    #[test]
    fn the_capsule_in_its_stretch() {
        // 300 x 36 at 125%: 375 wide, 10 px of margin (MARGIN 8).
        let (w, m) = (375, 10);
        assert_eq!(place_in((0, 1004), Side::Left, w, m), 10);
        assert_eq!(place_in((1555, 343), Side::Right, w, m), 1555 + 343 - 10 - 375);
        assert_eq!(place_in((1555, 343), Side::Center, w, m), 1555 + 343 - 10 - 375);
        // It fits with its margins, or not: the page is told the room
        // (the stretch less the margins) and narrows, or shows her alone.
        assert!(fits((0, 1004), w, m));
        assert!(!fits((1555, 343), w, m));
        assert!(fits((1555, 343), 300, m));
        assert!(!fits((1555, 343), 0, m));
    }

    #[test]
    fn the_capsule_as_wide_as_its_page_will_lay_it() {
        // At 125%: normal 375, narrow 300, her portrait alone 45; 10 px of margin.
        let (w, narrow, tight, m) = (375, 300, 45, 10);
        // Room for it as it is: that.
        assert_eq!(width_in((0, 949), w, narrow, tight, m), Some(375));
        // Just left of the tray, 363 px (the user's machine, 2026-11-08):
        // narrowed, laid there at once, not taken for no room at all.
        assert_eq!(width_in((1610, 363), w, narrow, tight, m), Some(300));
        assert_eq!(place_in((1610, 363), Side::Right, 300, m), 1610 + 363 - 10 - 300);
        // Too short for the narrowest: her portrait alone; too short for that: none.
        assert_eq!(width_in((1610, 100), w, narrow, tight, m), Some(45));
        assert_eq!(width_in((1610, 60), w, narrow, tight, m), None);
        // Set narrower than the narrowest (or narrowed already): never widened here.
        assert_eq!(width_in((1610, 363), 280, narrow, tight, m), Some(280));
        assert_eq!(width_in((0, 949), 300, narrow, tight, m), Some(300));
    }

    #[test]
    fn the_still_covers_only_the_islands_part_of_the_strip() {
        // The island's window (950 x 860 at (0, 580)) over the strip along
        // the bottom (2560 x 60 at (0, 1380)): its foot, the strip's height.
        let strip = (0, 1380, 2560, 60);
        assert_eq!(overlap((0, 580, 950, 860), strip), Some((0, 1380, 950, 60)));
        // Along the top, its head; at the right, cut at the strip's end.
        assert_eq!(overlap((1800, -20, 950, 860), (0, 0, 2560, 48)), Some((1800, 0, 760, 48)));
        // Off the strip, or only touching it: nothing.
        assert_eq!(overlap((0, 0, 950, 860), strip), None);
        assert_eq!(overlap((0, 520, 950, 860), strip), None);
    }
}
