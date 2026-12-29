//! Screen edges shared by layout and the native app bar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    // The setting's word (taskbarEdge); anything else is the bottom.
    pub fn of(word: &str) -> Edge {
        match word {
            "top" => Edge::Top,
            "left" => Edge::Left,
            "right" => Edge::Right,
            _ => Edge::Bottom,
        }
    }

    // The setting's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Edge::Top => "top",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }

    // Along the left or right of the screen: upright.
    pub fn is_side(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }

    // The strip this thick along this edge of a rect (x, y, w, h).
    pub fn strip(self, mon: (i32, i32, i32, i32), thickness: i32) -> (i32, i32, i32, i32) {
        match self {
            Edge::Top => (mon.0, mon.1, mon.2, thickness),
            Edge::Bottom => (mon.0, mon.1 + mon.3 - thickness, mon.2, thickness),
            Edge::Left => (mon.0, mon.1, thickness, mon.3),
            Edge::Right => (mon.0 + mon.2 - thickness, mon.1, thickness, mon.3),
        }
    }

    // A strip's inner side along this edge: where the work area stops.
    pub fn inner(self, strip: (i32, i32, i32, i32)) -> i32 {
        match self {
            Edge::Top => strip.1 + strip.3,
            Edge::Bottom => strip.1,
            Edge::Left => strip.0 + strip.2,
            Edge::Right => strip.0,
        }
    }

    // A rect's side along this edge (x, y, w, h).
    pub fn side_of(self, r: (i32, i32, i32, i32)) -> i32 {
        match self {
            Edge::Top => r.1,
            Edge::Bottom => r.1 + r.3,
            Edge::Left => r.0,
            Edge::Right => r.0 + r.2,
        }
    }

    // Whether a work area reaches into a strip along this edge.
    pub fn reaches(self, work: (i32, i32, i32, i32), strip: (i32, i32, i32, i32)) -> bool {
        let (side, inner) = (self.side_of(work), self.inner(strip));
        match self {
            Edge::Top | Edge::Left => side < inner,
            Edge::Bottom | Edge::Right => side > inner,
        }
    }

    // Whether a work area stops short of a strip along this edge (a gap
    // between them no maximized window reaches).
    pub fn short_of(self, work: (i32, i32, i32, i32), strip: (i32, i32, i32, i32)) -> bool {
        let (side, inner) = (self.side_of(work), self.inner(strip));
        match self {
            Edge::Top | Edge::Left => side > inner,
            Edge::Bottom | Edge::Right => side < inner,
        }
    }

    // Whether a strip lies along this edge of its display (x, y, w, h). One
    // told before the display changed lies where that edge was until it is
    // told anew: back from 1920×1080 to 2560×1440, the strip still at 1032
    // had the work area's bottom set there, and the new strip at 1392 had
    // 360 px above it no maximized window reached (2026-10-26).
    pub fn lies_along(self, strip: (i32, i32, i32, i32), mon: (i32, i32, i32, i32)) -> bool {
        self.side_of(strip) == self.side_of(mon)
    }

    // Where a work area's side along this edge is set: the strip's inner
    // side, when the work area reaches into the strip, or stops short of it
    // at the side last set for a strip of hers (`ours`: the strip moved, the
    // display at another scale, and the side set for the old one stayed);
    // None to leave it be (short of it otherwise: another bar's room, or
    // Windows' own).
    pub fn work_fix(self, work: (i32, i32, i32, i32), strip: (i32, i32, i32, i32), ours: Option<i32>) -> Option<i32> {
        let left_short = self.short_of(work, strip) && ours == Some(self.side_of(work));
        (self.reaches(work, strip) || left_short).then_some(self.inner(strip))
    }

    // The work area's sides other than this edge's (and the bottom, the
    // room Windows' own keeps: taskbar/ band_left) held in from the
    // display by as much as the strip is thick: a strip of hers along that
    // edge before, which Explorer, counting app bars again, kept (from the
    // right to the left, her taskbar on the main display alone, the right's
    // 60 px stayed: the test session, 2026-10-13). Each with the display's
    // side to give back. None along the bottom.
    pub fn stale_sides(self, work: (i32, i32, i32, i32), strip: (i32, i32, i32, i32), mon: (i32, i32, i32, i32)) -> Vec<(Edge, i32)> {
        if self == Edge::Bottom {
            return Vec::new();
        }
        let thick = if self.is_side() { strip.2 } else { strip.3 };
        [Edge::Top, Edge::Left, Edge::Right]
            .into_iter()
            .filter(|&e| e != self && (e.side_of(work) - e.side_of(mon)).abs() == thick)
            .map(|e| (e, e.side_of(mon)))
            .collect()
    }

    // A rect with its side along this edge moved to `side`.
    pub fn with_side(self, r: (i32, i32, i32, i32), side: i32) -> (i32, i32, i32, i32) {
        let (l, t, rt, b) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
        let (l, t, rt, b) = match self {
            Edge::Top => (l, side, rt, b),
            Edge::Bottom => (l, t, rt, side),
            Edge::Left => (side, t, rt, b),
            Edge::Right => (l, t, side, b),
        };
        (l, t, rt - l, b - t)
    }
}
