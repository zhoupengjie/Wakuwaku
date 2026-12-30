//! Off-screen interaction tests. No user window, Explorer or agent is needed.
use crate::{
    keyboard::Selection,
    layout::{Layout, Strip},
    paint::Resident,
};
use cpui::{App, Context, Offscreen, Theme, Ui};
use waku_ui_client::{Action, Power, Prompt, Rect, Session, State, Task};

struct Preview {
    view: Resident,
    state: State,
    actions: Vec<Action>,
}

impl App for Preview {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.view.draw(ui, &self.state, Layout::of(&self.state)) {
            self.actions.push(action);
        }
    }
}

struct Test {
    app: Preview,
    ctx: Context,
    surface: Offscreen,
}

impl Test {
    fn new(state: State) -> Self {
        let (w, h) = Layout::of(&state).size();
        let mut test = Self {
            surface: Offscreen::new_transparent(w, h, state.scale).unwrap(),
            app: Preview {
                state,
                view: Resident::new().unwrap(),
                actions: Vec::new(),
            },
            ctx: Context::new(Theme::dark()),
        };
        test.frame();
        test.frame();
        test
    }

    fn frame(&mut self) -> cpui::FrameOutput {
        self.ctx.frame(&mut self.surface, &mut self.app)
    }

    fn alpha(&self, x: usize, y: usize) -> u32 {
        let snapshot = self.surface.snapshot();
        snapshot.pixels[snapshot.width as usize * y + x] >> 24
    }

    fn press(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
    }

    fn release(&mut self) {
        self.ctx.input.released = true;
        self.ctx.input.down = false;
        self.frame();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.press(x, y);
        self.release();
    }
}

#[test]
fn island_sleeps_between_events_and_the_avatar_is_part_of_the_button() {
    let mut t = Test::new(State {
        scale: 1.5,
        rect: Rect {
            x: -171,
            y: 12,
            w: 342,
            h: 54,
        },
        visible: true,
        dark: true,
        zh: true,
        ..State::default()
    });
    let idle = t.frame();
    assert!(!idle.repaint && idle.wake.is_none());
    assert_eq!(idle.damaged, 0.);
    assert_eq!(t.alpha(0, 0), 0);
    assert_eq!(t.alpha(171, 27), 255);
    t.click(18., 18.);
    t.ctx.input.secondary = true;
    t.frame();
    assert_eq!(t.app.actions, [Action::Toggle, Action::Settings]);
}

#[test]
fn tray_buttons_and_pinned_tasks_send_only_their_current_keys() {
    let state = State {
        scale: 1.,
        rect: Rect {
            x: 0,
            y: 1032,
            w: 1280,
            h: 48,
        },
        visible: true,
        taskbar: true,
        bottom: true,
        tasks: vec![Task {
            key: 410,
            ..Task::default()
        }],
        tray: (90..98)
            .map(|key| Task {
                key,
                running: true,
                reachable: true,
                ..Task::default()
            })
            .collect(),
        ..State::default()
    };
    let row = Strip::of(Layout::of(&state).bar.unwrap(), &state);
    let mut t = Test::new(state);
    let hit_x = row.task(0).x + 21.;
    t.click(row.start.x + 21., 24.);
    t.click(hit_x, 24.);
    // An app vanishing between down and up must not select its replacement.
    t.press(hit_x, 24.);
    t.app.state.tasks[0].key = 411;
    t.release();
    t.frame();
    t.click(row.tray.unwrap().x + 14., 24.);
    t.ctx.input.secondary = true;
    t.frame();
    t.click(row.more.unwrap().x + 11., 24.);
    t.frame();
    t.click(row.tray.unwrap().x + 14., 24.);
    t.click(row.clock.x + 35., 24.);
    assert_eq!(
        t.app.actions,
        [
            Action::Start,
            Action::Task(410),
            Action::Tray {
                key: 90,
                right: false
            },
            Action::Tray {
                key: 90,
                right: true
            },
            Action::Tray {
                key: 95,
                right: false
            },
            Action::Calendar,
        ]
    );
}

fn tray_view() -> (Test, f32) {
    let state = State {
        scale: 1.,
        rect: Rect {
            x: 0,
            y: 0,
            w: 1280,
            h: 48,
        },
        visible: true,
        taskbar: true,
        bottom: true,
        tray: (31..=33)
            .map(|key| Task {
                key,
                title: format!("Icon {key}"),
                running: true,
                reachable: key != 33,
                ..Task::default()
            })
            .collect(),
        ..State::default()
    };
    let row = Strip::of(Layout::of(&state).bar.unwrap(), &state);
    (Test::new(state), row.tray.unwrap().x + 14.)
}

#[test]
fn keyboard_targets_follow_live_keys_and_skip_unreachable_tray_icons() {
    let mut state = State {
        visible: true,
        taskbar: true,
        tasks: (1..=2)
            .map(|key| Task {
                key,
                ..Task::default()
            })
            .collect(),
        tray: (1..=4)
            .map(|key| Task {
                key,
                reachable: key == 2 || key == 3,
                ..Task::default()
            })
            .collect(),
        ..State::default()
    };
    let first = Selection::step(&state, None, false, false).unwrap();
    let last = Selection::step(&state, Some(first), false, true).unwrap();
    assert_eq!(first.action(&state, false), Some(Action::Task(1)));
    assert_eq!(last.action(&state, false), Some(Action::Task(2)));
    assert_eq!(
        last.arrow(&state, false).unwrap().locate(&state),
        Some((false, 0))
    );
    assert_eq!(
        last.boundary(&state, false).unwrap().locate(&state),
        Some((false, 0))
    );
    let icon = last.tab(&state, false).unwrap();
    assert_eq!(
        icon.action(&state, false),
        Some(Action::Tray {
            key: 2,
            right: false
        })
    );
    assert_eq!(
        last.tab(&state, true).unwrap().action(&state, true),
        Some(Action::Tray {
            key: 3,
            right: true
        })
    );
    assert_eq!(
        icon.arrow(&state, true).unwrap().locate(&state),
        Some((true, 2))
    );
    state.tray.swap(1, 3);
    assert_eq!(icon.locate(&state), Some((true, 3)));
    state.tray[3].reachable = false;
    assert_eq!(icon.action(&state, false), None);
    state.tray[2].reachable = false;
    assert!(Selection::step(&state, None, true, false).is_none());
    state.tasks.pop();
    assert_eq!(last.action(&state, false), None);
    state.visible = false;
    assert_eq!(first.locate(&state), None);
    assert!(Selection::step(&state, None, false, true).is_none());
}

#[test]
fn keyboard_ring_advances_both_pages_without_clicking() {
    let (mut t, _) = tray_view();
    t.app.state.tasks = (1..=45)
        .map(|key| Task {
            key,
            active: key == 1,
            ..Task::default()
        })
        .collect();
    t.app.state.tray.extend((34..=37).map(|key| Task {
        key,
        ..Task::default()
    }));
    let s = &t.app.state;
    let row = Strip::of(Layout::of(s).bar.unwrap(), s);
    let app = row.task(44 % row.per_page);
    let tray = row.tray.unwrap().x + (6 % row.tray_per_page) as f32 * 28.;
    let app_focus = Selection::step(s, None, false, true).unwrap();
    let tray_focus = app_focus.tab(s, true).unwrap();
    let border = |t: &Test, x: f32| t.surface.snapshot().pixels[24 * 1280 + x as usize + 1];
    t.frame();
    t.frame();
    let old = border(&t, app.x);
    t.app.view.selection = Some(app_focus);
    t.frame();
    t.frame();
    assert_ne!(border(&t, app.x), old);
    let old = border(&t, tray);
    t.app.view.selection = Some(tray_focus);
    t.frame();
    let idle = t.frame();
    assert_ne!(border(&t, tray), old);
    assert!(!idle.repaint && idle.wake.is_none());
    assert!(t.app.actions.is_empty());
    t.app.view.selection = None;
    t.frame();
    t.click(app.x + 21., 24.);
    t.click(tray + 14., 24.);
    assert_eq!(
        t.app.actions,
        [
            Action::Task(45),
            Action::Tray {
                key: 37,
                right: false
            }
        ]
    );
}

#[test]
fn battery_icon_uses_the_charging_flag_and_ignores_session_mood() {
    let (mut t, _) = tray_view();
    t.app.state.battery = Some(76);
    let s = &t.app.state;
    let x = Strip::of(Layout::of(s).bar.unwrap(), s).quick.unwrap().x as usize;
    let icon = |t: &Test| {
        t.surface
            .snapshot()
            .pixels
            .as_chunks::<1280>()
            .0
            .iter()
            .flat_map(|row| row[x..x + 28].iter().copied())
            .collect::<Vec<_>>()
    };
    t.frame();
    t.frame();
    let plugged = icon(&t);
    t.app.state.power = Power::Battery;
    t.frame();
    assert_eq!(icon(&t), plugged);
    t.app.state.power = Power::Saver;
    t.frame();
    let saver = icon(&t);
    assert_ne!(saver, plugged);
    t.app.state.mood = "error".into();
    t.frame();
    assert_eq!(icon(&t), saver);
    t.app.state.power = Power::Normal;
    t.app.state.charging = true;
    t.frame();
    assert_ne!(icon(&t), plugged);
}

#[test]
fn the_system_double_press_is_consumed_once_on_the_same_live_tray_button() {
    let (mut t, x) = tray_view();
    t.click(x, 24.);
    t.frame();
    assert_eq!(t.app.view.tray_double(x, 24.), Some(Action::TrayDouble(31)));
    assert_eq!(t.app.view.tray_double(x, 24.), None);
    assert_eq!(
        t.app.actions,
        [Action::Tray {
            key: 31,
            right: false
        }]
    );

    // Moving across a cell boundary or replacing the icon cannot double-click it.
    t.click(x, 24.);
    assert_eq!(t.app.view.tray_double(x + 28., 24.), None);
    t.click(x, 24.);
    t.app.state.tray.swap(0, 1);
    t.frame();
    assert_eq!(t.app.view.tray_double(x, 24.), None);
    t.click(x, 24.);
    t.app.state.tray[0].reachable = false;
    t.frame();
    assert_eq!(t.app.view.tray_double(x, 24.), None);

    // A right press remains an independent menu request.
    t.click(x + 28., 24.);
    t.ctx.input.secondary = true;
    t.frame();
    assert_eq!(
        t.app.actions.last(),
        Some(&Action::Tray {
            key: 31,
            right: true
        })
    );
    assert_eq!(t.app.view.tray_double(x + 28., 24.), None);
}

#[test]
fn explorer_only_tray_icons_have_a_hover_hint_but_never_dispatch_input() {
    let (mut t, start) = tray_view();
    let x = start + 56.;
    let home = |t: &Test| {
        t.surface
            .snapshot()
            .pixels
            .as_chunks::<1280>()
            .0
            .iter()
            .flat_map(|row| row[8..210].iter().copied())
            .collect::<Vec<_>>()
    };
    let idle = home(&t);
    t.ctx.input.pointer = Some((x, 24.));
    t.frame();
    assert_ne!(home(&t), idle);
    t.click(x, 24.);
    t.ctx.input.secondary = true;
    t.frame();
    assert_eq!(t.app.view.tray_double(x, 24.), None);
    assert!(t.app.actions.is_empty());
    t.app.state.tray[2].reachable = true;
    t.frame();
    t.click(x, 24.);
    assert_eq!(
        t.app.actions,
        [Action::Tray {
            key: 33,
            right: false
        }]
    );
}

#[test]
fn only_the_head_can_be_returned_and_a_new_head_resets_the_preview() {
    let request = |id, app| Prompt {
        id,
        app,
        title: format!("Request {id}"),
        ..Prompt::default()
    };
    let mut t = Test::new(State {
        scale: 1.,
        rect: Rect {
            x: 0,
            y: 0,
            w: 360,
            h: 186,
        },
        visible: true,
        expanded: true,
        fallback: true,
        power: Power::Saver,
        prompts: vec![request(42, false), request(42, true), request(45, false)],
        ..State::default()
    });
    t.click(112., 158.);
    t.frame();
    t.click(283., 158.);
    assert!(t.app.actions.is_empty());
    // Even an identical numeric ID from a different source is a new head.
    t.app.state.prompts.remove(0);
    t.frame();
    t.click(283., 158.);
    assert_eq!(t.app.actions, [Action::Dismiss { id: 42, app: true }]);
    // Replacing the head while the button is held cannot dismiss its successor.
    t.press(283., 158.);
    t.app.state.prompts.remove(0);
    t.release();
    assert_eq!(t.app.actions.len(), 1);
}

#[test]
fn saver_card_leaves_the_desktop_clear_and_hands_back_instead_of_answering() {
    let mut t = Test::new(State {
        scale: 1.,
        rect: Rect {
            x: 0,
            y: 0,
            w: 960,
            h: 228,
        },
        taskbar: true,
        visible: true,
        bottom: true,
        zh: true,
        expanded: true,
        fallback: true,
        power: Power::Saver,
        prompts: vec![Prompt {
            id: 77,
            app: true,
            actionable: true,
            source: "Codex".into(),
            title: "很长的工作区名称 🏳️‍🌈 が".repeat(12),
            ..Prompt::default()
        }],
        sessions: vec![Session {
            id: "task".into(),
            jump: true,
            ..Session::default()
        }],
        ..State::default()
    });
    assert_eq!(t.alpha(700, 50), 0);
    assert_eq!(t.alpha(700, 216), 255);
    assert_eq!(t.alpha(120, 35), 255);
    t.click(700., 50.);
    t.click(301., 144.);
    t.click(120., 144.);
    t.frame();
    t.click(301., 144.);
    t.click(344., 25.);
    assert_eq!(
        t.app.actions,
        [
            Action::Dismiss { id: 77, app: true },
            Action::Jump("task".into()),
            Action::Close,
        ]
    );
}
