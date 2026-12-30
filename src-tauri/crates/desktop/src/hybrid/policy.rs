//! The output drives the device choice. A power event changes the amount of
//! work we allow, never the entire machine's graphics settings.
use super::{Adapter, Power, Rect};
use crate::screen::Area;
use std::ffi::OsStr;
use std::time::Duration;

/// Her saved layout must never opt her into an unfinished renderer.
/// Old shortcuts pass --hybrid, even when their owner only wants to open
/// Wakuwaku. Keep those on the same pages as Explorer and logon launches.
pub const NATIVE_PREVIEW: &str = "--native-preview";

pub fn native_preview_requested(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> bool {
    let mut preview = false;
    for arg in args {
        let arg = arg.as_ref();
        if arg == "--classic" {
            return false;
        }
        preview |= arg == NATIVE_PREVIEW;
    }
    preview
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supply {
    pub plugged: Option<bool>,
    pub percent: Option<u8>,
    pub saver: bool,
    pub critical: bool,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub power: Power,
    pub fps: u8,
    pub network: Option<Duration>,
    pub allow_panel: bool,
}

impl Supply {
    pub fn budget(self, visible: bool, quiet: bool) -> Budget {
        let power = if self.saver || self.critical {
            Power::Saver
        } else if self.plugged == Some(false) {
            Power::Battery
        } else {
            Power::Normal
        };
        let (fps, seconds) = match power {
            Power::Normal => (60, 2),
            Power::Battery => (30, 6),
            Power::Saver => (0, 0),
        };
        let active = visible && !quiet;
        Budget {
            power,
            fps: if active { fps } else { 0 },
            network: (active && seconds > 0).then_some(Duration::from_secs(seconds)),
            allow_panel: active && power != Power::Saver,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub resident: Rect,
    pub panel: Rect,
}

impl Layout {
    /// The real strip is always the last 48 logical pixels of the worker.
    /// Her fallback is part of that HWND, never a second competing appbar.
    pub fn for_area(area: Area, taskbar: bool, bottom: bool, fallback: bool) -> Self {
        let (x, y, w, h) = area.mon;
        let px = |v: i32| (v as f64 * area.sf).round() as i32;
        let width = w.max(1);
        let height = h.max(1);
        let fit = |min: i32, max: i32, size: i32| size.min(max).max(min.min(max));
        let resident_w = if taskbar {
            width
        } else {
            fit(1, width, px(if fallback { 360 } else { 228 }))
        };
        let resident_h = fit(
            1,
            height,
            px(match (taskbar, fallback) {
                (true, true) => 228,
                (true, false) => 48,
                (false, true) => 186,
                (false, false) => 36,
            }),
        );
        let pad = px(8);
        let foot = (area.y + area.h).min(y + height);
        let top = if taskbar {
            y + height - resident_h
        } else if bottom {
            foot - resident_h - pad
        } else {
            area.y + pad
        };
        let resident = Rect {
            x: x + (width - resident_w) / 2,
            y: top.clamp(y, y + height - resident_h),
            w: resident_w,
            h: resident_h,
        };
        let panel_w = fit(1, (width - 2 * pad).max(1), px(420));
        let space = if bottom || taskbar {
            resident.y - y - pad
        } else {
            y + height - resident.y - resident.h - pad
        };
        let panel_h = fit(1, space.max(1), px(400));
        let panel = Rect {
            x: if taskbar {
                x + pad.min(width - panel_w)
            } else {
                x + (width - panel_w) / 2
            },
            y: if bottom || taskbar {
                (resident.y - pad - panel_h).max(y)
            } else {
                (resident.y + resident.h + pad).min(y + height - panel_h)
            },
            w: panel_w,
            h: panel_h,
        };
        Self { resident, panel }
    }
}

/// Only a healthy renderer can replace an active one. The old worker keeps
/// its state until the candidate has acknowledged the reveal, not just spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    Revealing,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    Reject,
    Reveal,
    Adopt,
}

#[derive(Debug)]
pub struct Handoff {
    pub stage: Stage,
    pub target: Option<Adapter>,
    expected: u64,
    frames: u64,
    window: Option<isize>,
}

impl Handoff {
    pub fn new(target: Option<Adapter>, revision: u64) -> Self {
        Self {
            stage: Stage::Preparing,
            target,
            expected: revision,
            frames: 0,
            window: None,
        }
    }

    pub fn expect(&mut self, revision: u64) {
        self.expected = revision;
    }

    /// Window ownership, visibility and position are checked separately by
    /// the platform. An old acknowledgment can never promote a new scene.
    pub fn confirm(
        &mut self,
        revision: u64,
        hwnd: isize,
        actual: Option<Adapter>,
        presents: u64,
    ) -> Decision {
        if revision < self.expected {
            return Decision::Ignore;
        }
        if revision != self.expected
            || hwnd == 0
            || self.window.is_some_and(|w| w != hwnd)
            || actual.is_none()
            || self.target.is_some_and(|target| actual != Some(target))
            || presents < 2
            || presents < self.frames
        {
            return Decision::Reject;
        }
        self.target = actual;
        self.window = Some(hwnd);
        match self.stage {
            Stage::Preparing => {
                self.stage = Stage::Revealing;
                self.frames = presents;
                Decision::Reveal
            }
            Stage::Revealing if presents == self.frames => Decision::Ignore,
            Stage::Revealing => {
                self.stage = Stage::Live;
                self.frames = presents;
                Decision::Adopt
            }
            Stage::Live => Decision::Ignore,
        }
    }
}
