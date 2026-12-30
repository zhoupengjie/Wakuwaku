//! Keep the selected identity across host snapshots, never the slot it was in.
use waku_ui_client::{Action, State, Task};

#[derive(Clone, Copy)]
pub(crate) struct Selection {
    tray: bool,
    key: u64,
}

impl Selection {
    fn entries(s: &State, tray: bool) -> &[Task] {
        if !s.visible || !s.taskbar {
            &[]
        } else if tray {
            &s.tray
        } else {
            &s.tasks
        }
    }

    pub fn locate(self, s: &State) -> Option<(bool, usize)> {
        Self::entries(s, self.tray)
            .iter()
            .position(|t| t.key == self.key && (!self.tray || t.reachable))
            .map(|i| (self.tray, i))
    }

    pub fn step(s: &State, current: Option<Self>, tray: bool, back: bool) -> Option<Self> {
        let entries = Self::entries(s, tray);
        let n = entries.len();
        if n == 0 {
            return None;
        }
        let from = current
            .filter(|c| c.tray == tray)
            .and_then(|c| c.locate(s))
            .map_or(if back { 0 } else { n - 1 }, |(_, i)| i);
        // Wrap once, skipping any read-only tray icons.
        (1..=n)
            .map(|offset| {
                let i = if back {
                    from + n - offset
                } else {
                    from + offset
                };
                &entries[i % n]
            })
            .find(|entry| !tray || entry.reachable)
            .map(|entry| Self {
                tray,
                key: entry.key,
            })
    }

    pub fn arrow(self, s: &State, back: bool) -> Option<Self> {
        Self::step(s, Some(self), self.tray, back)
    }

    pub fn tab(self, s: &State, back: bool) -> Option<Self> {
        Self::step(s, None, !self.tray, back).or_else(|| self.arrow(s, back))
    }

    pub fn boundary(self, s: &State, end: bool) -> Option<Self> {
        Self::step(s, None, self.tray, end)
    }

    pub fn action(self, s: &State, menu: bool) -> Option<Action> {
        self.locate(s)?;
        if self.tray {
            Some(Action::Tray {
                key: self.key,
                right: menu,
            })
        } else if !menu {
            Some(Action::Task(self.key))
        } else {
            None
        }
    }
}
