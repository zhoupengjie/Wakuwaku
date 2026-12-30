//! One set of logical rectangles for painting and for the physical hit region.
use cpui::Rect;
use waku_ui_client::State;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Layout {
    pub bounds: waku_ui_client::Rect,
    pub scale: f32,
    pub bar: Option<Rect>,
    pub card: Option<Rect>,
    pub capsule: Option<Rect>,
}

impl Layout {
    pub fn of(s: &State) -> Self {
        let scale = s.scale;
        let (w, h) = (s.rect.w as f32 / scale, s.rect.h as f32 / scale);
        let full = Rect::new(0., 0., w, h);
        let bar = s.taskbar.then(|| {
            let y = if s.bottom && s.fallback { h - 48. } else { 0. };
            Rect::new(0., y, w, h.min(48.))
        });
        let card = s.fallback.then(|| match bar {
            Some(b) => Rect::new(
                8.,
                if s.bottom { 0. } else { b.h + 8. },
                360_f32.min(w - 16.),
                h - b.h - 8.,
            ),
            None => full,
        });
        Self {
            bounds: s.rect,
            scale,
            bar,
            card,
            capsule: (!s.taskbar && !s.fallback).then_some(full),
        }
    }

    pub fn size(self) -> (f32, f32) {
        (
            self.bounds.w as f32 / self.scale,
            self.bounds.h as f32 / self.scale,
        )
    }
}

pub(crate) struct Strip {
    pub home: Rect,
    pub settings: Option<Rect>,
    pub quick: Option<Rect>,
    pub network: Option<Rect>,
    pub clock: Rect,
    pub tray: Option<Rect>,
    pub more: Option<Rect>,
    pub tray_per_page: usize,
    pub start: Rect,
    pub previous: Option<Rect>,
    pub next: Option<Rect>,
    pub per_page: usize,
}

impl Strip {
    pub fn of(bar: Rect, state: &State) -> Self {
        let w = bar.w;
        let y = bar.y + (bar.h - 40.) / 2.;
        let chip = if w >= 720. {
            202.
        } else if w >= 600. {
            154.
        } else {
            40.
        };
        let home = Rect::new(8., y + 2., chip, 36.);
        let mut edge = w - 6.;
        let mut take = |width: f32| {
            edge -= width;
            Rect::new(edge, y, width, 40.)
        };
        let clock = take(if w >= 450. { 90. } else { 60. });
        let quick = (w >= 450.).then(|| take(if state.battery.is_some() { 70. } else { 42. }));
        let settings = (w >= 490.).then(|| take(37.));
        let lanes = (w >= 720. && (!state.down.is_empty() || !state.up.is_empty())).then_some(95.);
        // Keep one Start, one app and two page arrows available at 320 dp.
        let spare = edge - home.x - home.w - 12. - 132. - lanes.unwrap_or_default();
        let fit = ((spare / 28.) as usize).min(5);
        let paged_tray = state.tray.len() > fit;
        let tray_per_page = if paged_tray {
            (((spare - 22.) / 28.) as usize).clamp(1, 5)
        } else {
            fit.max(1)
        };
        let tray_width = state.tray.len().min(tray_per_page) as f32 * 28.;
        let tray = (tray_width > 0.).then(|| {
            edge -= tray_width;
            Rect::new(edge, y, tray_width, 40.)
        });
        let more = paged_tray.then(|| {
            edge -= 22.;
            Rect::new(edge, y, 22., 40.)
        });
        let network = lanes.map(|width| {
            edge -= width;
            Rect::new(edge, y, width, 40.)
        });
        // Center the Start button and apps as a group. Stop short of both
        // ends even on a small, high-DPI screen or with dozens of tasks.
        let left = home.x + home.w + 6.;
        let right = edge - 6.;
        let available = right - left;
        let count = state.tasks.len();
        let paged = (count + 1) as f32 * 42. > available;
        let controls = if paged { 48. } else { 0. };
        let per_page = (((available - controls) / 42.) as usize)
            .saturating_sub(1)
            .max(1);
        let used = (per_page.min(count) + 1) as f32 * 42. + controls;
        let x = ((w - used) / 2.).min(right - used).max(left).round();
        let start = Rect::new(x, y, 42., 40.);
        let previous = paged.then(|| Rect::new(x + 42., y, 24., 40.));
        let next = paged.then(|| Rect::new(x + used - 24., y, 24., 40.));
        Self {
            home,
            settings,
            quick,
            network,
            clock,
            tray,
            more,
            tray_per_page,
            start,
            previous,
            next,
            per_page,
        }
    }

    pub fn task(&self, slot: usize) -> Rect {
        let first = self.previous.unwrap_or(self.start);
        Rect::new(first.x + first.w + slot as f32 * 42., first.y, 42., first.h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waku_ui_client::Task;

    #[test]
    fn raised_card_only_covers_the_left_side_above_the_strip() {
        let state = State {
            scale: 1.5,
            rect: waku_ui_client::Rect {
                x: -1920,
                y: 738,
                w: 1920,
                h: 342,
            },
            taskbar: true,
            bottom: true,
            fallback: true,
            ..State::default()
        };
        let shape = Layout::of(&state);
        assert_eq!(shape.bar, Some(Rect::new(0., 180., 1280., 48.)));
        assert_eq!(shape.card, Some(Rect::new(8., 0., 360., 172.)));
        assert_eq!(shape.capsule, None);
    }

    #[test]
    fn wide_and_narrow_bars_keep_controls_clear_of_each_other() {
        let mut state = State {
            battery: Some(41),
            down: "342 KB/s".into(),
            ..State::default()
        };
        for n in [0, 1, 3, 12, 48, 96] {
            state.tray.resize_with(n, Task::default);
            state.tasks.resize_with(n, Task::default);
            for width in 320..=2500 {
                let row = Strip::of(Rect::new(0., 0., width as f32, 48.), &state);
                let mut controls = vec![row.home, row.start];
                controls.extend(row.previous);
                controls.extend((0..n.min(row.per_page)).map(|i| row.task(i)));
                controls.extend(row.next);
                controls.extend(row.network);
                controls.extend(row.more);
                controls.extend(row.tray);
                controls.extend(row.settings);
                controls.extend(row.quick);
                controls.push(row.clock);
                for pair in controls.windows(2) {
                    assert!(
                        pair[0].x + pair[0].w <= pair[1].x,
                        "overlap at {width} with {n} tasks"
                    );
                }
                assert_eq!(row.next.is_some(), n > row.per_page);
                assert_eq!(row.more.is_some(), n > row.tray_per_page);
            }
        }
    }
}
