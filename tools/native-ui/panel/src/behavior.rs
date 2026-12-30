//! Timing decisions are independent of the frame rate and of GPUI's event loop.
use std::time::{Duration, Instant};
use waku_ui_client::{Action, Adapter, Prompt, State};

const ARM: Duration = Duration::from_millis(600);

/// Once the host has seen her first frame, a different adapter needs a new
/// handoff. Even a still-responsive message pump can lose its render target.
#[derive(Default)]
pub struct FrameWatch {
    confirmed: Option<Adapter>,
    pending: Option<(u64, Instant)>,
}

impl FrameWatch {
    pub fn confirm(&mut self, actual: Option<Adapter>) -> Option<Adapter> {
        let actual = actual?;
        (*self.confirmed.get_or_insert(actual) == actual).then_some(actual)
    }

    pub fn current(&self, actual: Option<Adapter>) -> bool {
        actual.is_some() && self.confirmed == actual
    }

    pub fn expect(&mut self, count: u64, now: Instant) {
        // A stream of content changes must not keep moving the deadline.
        if self.pending.is_none_or(|(n, _)| n < count) {
            self.pending = Some((count, now));
        }
    }

    pub fn clear_pending(&mut self) {
        self.pending = None;
    }

    pub fn healthy(&mut self, actual: Option<Adapter>, count: u64, now: Instant) -> bool {
        if !self.current(actual) {
            return false;
        }
        if let Some((before, sent)) = self.pending {
            if count <= before {
                return now.saturating_duration_since(sent) < Duration::from_secs(2);
            }
            self.clear_pending();
        }
        true
    }
}

#[derive(Clone, Copy, Default)]
pub enum Gate {
    #[default]
    Closed,
    Waiting(Instant),
    Ready,
    Sent,
}

impl Gate {
    pub fn new(state: &State, now: Instant) -> Self {
        if !state.visible || state.prompts.is_empty() {
            Self::Closed
        } else {
            // The web panel waits this long too. A click already on its way
            // to the app below her must not answer the new question.
            Self::Waiting(now + ARM)
        }
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if matches!(self, Self::Waiting(until) if now >= *until) {
            *self = Self::Ready;
            true
        } else {
            false
        }
    }

    pub fn answer(&mut self, prompt: &Prompt, decision: Option<bool>) -> Option<Action> {
        if !matches!(self, Self::Ready) {
            return None;
        }
        let (id, app) = (prompt.id, prompt.app);
        let action = match decision {
            None => Action::Dismiss { id, app },
            Some(allow) if prompt.actionable => Action::Answer { id, app, allow },
            _ => return None,
        };
        *self = Self::Sent;
        Some(action)
    }
}

#[derive(Clone, Copy)]
pub struct Motion {
    pub closing: bool,
    start: Instant,
    from: f32,
}

impl Motion {
    pub fn open(now: Instant) -> Self {
        Self {
            closing: false,
            start: now,
            from: 0.,
        }
    }

    pub fn close(now: Instant, progress: f32) -> Self {
        Self {
            closing: true,
            start: now,
            from: progress,
        }
    }

    pub fn step(self, now: Instant, fps: u8) -> (f32, Option<Duration>) {
        let duration = if self.closing { 0.110 } else { 0.160 };
        let t = now.saturating_duration_since(self.start).as_secs_f32() / duration;
        if fps == 0 || t >= 1. {
            return (if self.closing { 0. } else { 1. }, None);
        }
        let progress = if self.closing {
            self.from * (1. - t * t)
        } else {
            1. - (1. - t).powi(3)
        };
        (progress, Some(Duration::from_secs_f64(1. / f64::from(fps))))
    }
}

/// The highlight can move before a choice is confirmed. Only the next
/// snapshot from the host changes her actual home or the page on display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickItem {
    Back,
    Bar,
    Top,
    Bottom,
    Full,
}

impl QuickItem {
    pub fn current(state: &State) -> Self {
        if state.taskbar {
            Self::Bar
        } else if state.bottom {
            Self::Bottom
        } else {
            Self::Top
        }
    }

    pub fn action(self) -> Action {
        match self {
            Self::Back => Action::Quick(false),
            Self::Bar => Action::Home {
                taskbar: true,
                bottom: true,
            },
            Self::Top => Action::Home {
                taskbar: false,
                bottom: false,
            },
            Self::Bottom => Action::Home {
                taskbar: false,
                bottom: true,
            },
            Self::Full => Action::Settings,
        }
    }

    pub fn navigate(self, key: &str, shift: bool, current: Self) -> Option<Self> {
        use QuickItem::*;
        let next = match key {
            "home" => Back,
            "end" => Full,
            "tab" if shift => match self {
                Back => Full,
                Bar => Back,
                Top => Bar,
                Bottom => Top,
                Full => Bottom,
            },
            "tab" => match self {
                Back => Bar,
                Bar => Top,
                Top => Bottom,
                Bottom => Full,
                Full => Back,
            },
            "down" => {
                if self == Back {
                    current
                } else {
                    Full
                }
            }
            "up" => {
                if self == Full {
                    current
                } else {
                    Back
                }
            }
            "right" => match self {
                Bar => Top,
                Top => Bottom,
                Bottom => Bar,
                _ => current,
            },
            "left" => match self {
                Bar => Bottom,
                Top => Bar,
                Bottom => Top,
                _ => current,
            },
            _ => return None,
        };
        Some(next)
    }
}

/// Check the current snapshot even for a click that began on the old page.
/// A prompt preempts both session navigation and every settings action.
pub fn can_perform(state: &State, action: &Action) -> bool {
    if !state.visible {
        return false;
    }
    if *action == Action::Close {
        return true;
    }
    if !state.prompts.is_empty() {
        return false;
    }
    match action {
        Action::Quick(open) => state.quick != *open,
        Action::Settings => state.quick,
        Action::Home { taskbar, bottom } => {
            state.quick && (!*taskbar || *bottom) && action != &QuickItem::current(state).action()
        }
        Action::Jump(id) => !state.quick && state.sessions.iter().any(|s| s.jump && &s.id == id),
        // Answers have a separate gate and never pass through this path.
        _ => false,
    }
}

pub fn layout_changed(before: &State, after: &State) -> bool {
    before.visible != after.visible
        || before.rect != after.rect
        || before.bottom != after.bottom
        || before.scale != after.scale
}

pub fn content_changed(before: &State, after: &State) -> bool {
    // The taskbar clock, network counters and app icons live with CPUI.
    if before.dark != after.dark || before.zh != after.zh || before.prompts != after.prompts {
        return true;
    }
    if !after.prompts.is_empty() {
        return false;
    }
    before.quick != after.quick
        || before.power != after.power
        || before.battery != after.battery
        || if after.quick {
            before.taskbar != after.taskbar || before.fps != after.fps
        } else {
            before.sessions != after.sessions
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmed_adapter_survives_a_layout_change_but_never_silently_switches() {
        let now = Instant::now();
        let original = Some((-2, u32::MAX));
        let replacement = Some((0, u32::MAX));
        let mut watch = FrameWatch::default();
        assert_eq!(watch.confirm(None), None);
        assert!(!watch.healthy(original, 0, now));
        assert_eq!(watch.confirm(original), original);
        watch.clear_pending();
        assert!(watch.healthy(original, 5, now));
        assert!(!watch.healthy(None, 5, now));
        assert!(!watch.healthy(replacement, 6, now));
        assert_eq!(watch.confirm(replacement), None);
        assert_eq!(watch.confirm(original), original);
    }

    #[test]
    fn a_quiet_panel_can_sleep_but_repeated_content_cannot_mask_a_stalled_frame() {
        let now = Instant::now();
        let adapter = Some((0, 43));
        let mut watch = FrameWatch::default();
        assert_eq!(watch.confirm(adapter), adapter);
        assert!(watch.healthy(adapter, 2, now));
        let later = now + Duration::from_secs(30);
        assert!(watch.healthy(adapter, 2, later));
        watch.expect(2, later);
        watch.expect(2, later + Duration::from_secs(1));
        assert!(!watch.healthy(adapter, 2, later + Duration::from_secs(2)));
        assert!(watch.healthy(adapter, 3, later + Duration::from_secs(2)));
        assert!(watch.healthy(adapter, 3, later + Duration::from_secs(30)));
    }

    #[test]
    fn only_the_explicit_full_settings_choice_leaves_native_mode() {
        let mut state = State {
            visible: true,
            ..Default::default()
        };
        assert!(can_perform(&state, &Action::Quick(true)));
        assert!(!can_perform(&state, &Action::Settings));
        assert!(!can_perform(&state, &QuickItem::Bar.action()));

        state.quick = true;
        assert!(!can_perform(&state, &Action::Quick(true)));
        assert_eq!(QuickItem::Back.action(), Action::Quick(false));
        assert!(can_perform(&state, &QuickItem::Back.action()));
        assert_eq!(QuickItem::Full.action(), Action::Settings);
        assert!(can_perform(&state, &QuickItem::Full.action()));
        state.visible = false;
        assert!(!can_perform(&state, &QuickItem::Full.action()));
    }

    #[test]
    fn an_approval_blocks_even_a_settings_click_already_in_flight() {
        let mut state = State {
            visible: true,
            quick: true,
            prompts: vec![Prompt::default()],
            ..Default::default()
        };
        for item in [
            QuickItem::Back,
            QuickItem::Bar,
            QuickItem::Bottom,
            QuickItem::Full,
        ] {
            assert!(!can_perform(&state, &item.action()));
        }
        assert!(can_perform(&state, &Action::Close));
        state.quick = false;
        assert!(!can_perform(&state, &Action::Quick(true)));
    }

    #[test]
    fn her_three_positions_round_trip_without_selecting_full_settings() {
        use QuickItem::*;
        let mut state = State {
            visible: true,
            quick: true,
            ..Default::default()
        };
        for (item, taskbar, bottom) in [
            (Bar, true, true),
            (Bottom, false, true),
            (Top, false, false),
        ] {
            assert_eq!(item.action(), Action::Home { taskbar, bottom });
            assert!(can_perform(&state, &item.action()));
            state.taskbar = taskbar;
            state.bottom = bottom;
            assert_eq!(QuickItem::current(&state), item);
            assert!(!can_perform(&state, &item.action()));
            assert!(can_perform(&state, &Back.action()));
        }
        assert!(!can_perform(
            &state,
            &Action::Home {
                taskbar: true,
                bottom: false
            }
        ));
    }

    #[test]
    fn quick_keys_move_focus_without_applying_the_choice() {
        use QuickItem::*;
        assert_eq!(Top.navigate("right", false, Top), Some(Bottom));
        assert_eq!(Bar.navigate("left", false, Top), Some(Bottom));
        assert_eq!(Bottom.navigate("right", false, Top), Some(Bar));
        assert_eq!(Back.navigate("down", false, Top), Some(Top));
        assert_eq!(Top.navigate("down", false, Top), Some(Full));
        assert_eq!(Full.navigate("up", false, Top), Some(Top));
        assert_eq!(Back.navigate("tab", true, Top), Some(Full));
        assert_eq!(Full.navigate("tab", false, Top), Some(Back));
        assert_eq!(Top.navigate("enter", false, Top), None);
    }

    #[test]
    fn the_quick_page_redraws_for_its_own_fields_only() {
        let base = State::default();
        let mut quick = base.clone();
        quick.quick = true;
        assert!(content_changed(&base, &quick));
        let mut changed = quick.clone();
        changed.sessions.push(Default::default());
        changed.down = "1 MB/s".into();
        assert!(!content_changed(&quick, &changed));
        changed.fps = 30;
        assert!(content_changed(&quick, &changed));
        changed.fps = 0;
        changed.taskbar = true;
        assert!(content_changed(&quick, &changed));
        changed.taskbar = false;
        changed.battery = Some(87);
        assert!(content_changed(&quick, &changed));
    }

    #[test]
    fn each_new_request_has_its_own_delay_and_one_answer() {
        let now = Instant::now();
        let mut state = State {
            visible: true,
            prompts: vec![Prompt {
                id: 8,
                app: true,
                actionable: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut gate = Gate::new(&state, now);
        assert!(!gate.expire(now + ARM - Duration::from_millis(1)));
        assert_eq!(gate.answer(&state.prompts[0], Some(true)), None);
        assert!(gate.expire(now + ARM));
        assert_eq!(
            gate.answer(&state.prompts[0], Some(false)),
            Some(Action::Answer {
                id: 8,
                app: true,
                allow: false
            })
        );
        assert_eq!(gate.answer(&state.prompts[0], Some(true)), None);

        state.prompts[0] = Prompt {
            id: 8,
            ..Default::default()
        };
        let mut next = Gate::new(&state, now + ARM);
        assert_eq!(next.answer(&state.prompts[0], None), None);
        assert!(next.expire(now + ARM + ARM));
        assert_eq!(next.answer(&state.prompts[0], Some(true)), None);
        assert_eq!(next.answer(&state.prompts[0], Some(false)), None);
        assert_eq!(
            next.answer(&state.prompts[0], None),
            Some(Action::Dismiss { id: 8, app: false })
        );
    }

    #[test]
    fn counter_ticks_do_not_request_frames() {
        let a = State::default();
        let mut b = a.clone();
        b.revision += 1;
        b.down = "3 MB/s".into();
        b.clock = "16:20".into();
        assert!(!layout_changed(&a, &b) && !content_changed(&a, &b));
        b.visible = true;
        assert!(layout_changed(&a, &b));
        b.dark = true;
        assert!(content_changed(&a, &b));
    }

    #[test]
    fn motion_stops_at_the_endpoint_or_immediately_without_a_budget() {
        let now = Instant::now();
        let opening = Motion::open(now);
        assert_eq!(opening.step(now, 0), (1., None));
        let (middle, delay) = opening.step(now + Duration::from_millis(80), 24);
        assert!(middle > 0. && middle < 1.);
        assert!(delay.unwrap() >= Duration::from_millis(41));
        let closing = Motion::close(now, middle);
        assert_eq!(closing.step(now, 60).0, middle);
        assert_eq!(closing.step(now, 0), (0., None));
        assert_eq!(closing.step(now + Duration::from_secs(1), 60), (0., None));
    }
}
