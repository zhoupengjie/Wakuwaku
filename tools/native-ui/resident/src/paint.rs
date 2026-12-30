//! Immediate-mode UI. Cached bitmaps and the selected page are local view
//! state. Only the core knows what a task, session or prompt can do.
use crate::{
    keyboard::Selection,
    layout::{Layout, Strip},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use cpui::{
    Bitmap, Color, CursorIcon, Font, FontWeight, IconName, Painter, Rect, Response, Style, Ui,
    accesskit,
};
use std::{borrow::Cow, hash::Hash};
use unicode_segmentation::UnicodeSegmentation;
use waku_ui_client::{Action, Power, Prompt, State, Task, agent_name};

const AVATAR: &[u8] = include_bytes!("../../../../src-tauri/icons/icon.png");
const TITLE: Font = Font::ui(13.).weight(FontWeight(600));
const SMALL: Font = Font::ui(12.);
const VALUE: Font = Font::ui(12.).tabular_nums();

fn tr<'a>(zh: bool, cn: &'a str, en: &'a str) -> &'a str {
    if zh { cn } else { en }
}

fn prompt_source(request: &Prompt) -> &str {
    if request.app {
        &request.source
    } else {
        agent_name(&request.source)
    }
}

#[derive(Clone, Copy)]
struct Ink {
    bg: Color,
    soft: Color,
    text: Color,
    muted: Color,
    edge: Color,
    accent: Color,
    status: Color,
    label: &'static str,
}

impl Ink {
    fn of(state: &State, mood: &str) -> Self {
        let tint = |dark, light| Color::hex(if state.dark { dark } else { light });
        let muted = tint(0xb0bbc8, 0x59677a);
        let accent = tint(0x83bcff, 0x195dbb);
        let (cn, en, status) = match mood {
            "working" => ("运行中", "Working", accent),
            "waiting" => ("等你回复", "Waiting", tint(0xffc56e, 0x995700)),
            "review" => ("待审阅", "Review", tint(0xc8aaff, 0x7346bc)),
            "done" => ("已完成", "Done", tint(0x66e6b1, 0x087650)),
            "error" => ("出错了", "Error", tint(0xff878b, 0xb82636)),
            _ => ("空闲", "Idle", muted),
        };
        Self {
            bg: tint(0x15181f, 0xf8f9fc),
            soft: tint(0x262b35, 0xe9edf4),
            text: tint(0xf5f7fb, 0x182233),
            muted,
            edge: tint(0x3b414c, 0xcbd2de),
            accent,
            status,
            label: tr(state.zh, cn, en),
        }
    }
}

fn at(area: Rect) -> Style {
    Style::row()
        .absolute()
        .left(area.x)
        .top(area.y)
        .size(area.w, area.h)
}

fn canvas(ui: &mut Ui<'_>, area: Rect, draw: impl FnOnce(&mut Painter<'_>)) {
    ui.container(at(area)).children(|ui| {
        ui.canvas(area.w, area.h).pointer_events_none().paint(draw);
    });
}

fn image(ui: &mut Ui<'_>, bitmap: &Bitmap, x: f32, y: f32, size: f32) {
    ui.container(at(Rect::new(x, y, size, size)))
        .children(|ui| {
            ui.image(bitmap).size(size, size);
        });
}

// Add the hit target last so the copy, icon and padding act as one button.
// Keying by the actual task or request avoids acting on a replacement row.
fn button(ui: &mut Ui<'_>, key: impl Hash, area: Rect, label: &str) -> Response {
    let hit = ui.key((key, area.x.to_bits(), area.y.to_bits()), |ui| {
        ui.container(at(area)).children(|ui| {
            ui.canvas(area.w, area.h)
                .aria_role(accesskit::Role::Button)
                .aria_label(label)
                .paint(|_| {})
        })
    });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit
}

fn hovered(ui: &Ui<'_>, rect: Rect) -> bool {
    ui.pointer().is_some_and(|(x, y)| rect.contains(x, y))
}

fn center(p: &mut Painter<'_>, font: Font, x: f32, y: f32, text: &str, color: Color) {
    p.text(
        font,
        ((x - p.measure(font, text) / 2.).round(), y),
        text,
        color,
    );
}

// Shape the actual string rather than guessing a width from the number of
// characters. Binary search keeps even a long terminal title inexpensive.
fn fit<'a>(p: &Painter<'_>, font: Font, text: &'a str, width: f32) -> Cow<'a, str> {
    let text = text.lines().next().unwrap_or_default().trim();
    if width <= 0. {
        return Cow::Borrowed("");
    }
    if p.measure(font, text) <= width {
        return Cow::Borrowed(text);
    }
    let budget = width - p.measure(font, "…");
    if budget <= 0. {
        return Cow::Borrowed("");
    }
    let cuts: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let count = cuts.partition_point(|i| p.measure(font, &text[..*i]) <= budget);
    let end = cuts[count.saturating_sub(1)];
    Cow::Owned(format!("{}…", &text[..end]))
}

fn text(p: &mut Painter<'_>, rect: Rect, font: Font, line: &str, color: Color) {
    let line = fit(p, font, line, rect.w);
    p.text(font, (rect.x, rect.y), line, color);
}

fn tile(ui: &mut Ui<'_>, area: Rect, ink: Ink, active: bool, draw: impl FnOnce(&mut Painter<'_>)) {
    let over = hovered(ui, area);
    canvas(ui, area, |p| {
        if over || active {
            let fill = if over {
                ink.bg.mix(ink.text, 0.12)
            } else {
                ink.soft
            };
            p.rounded(Rect::new(1., 1., area.w - 2., area.h - 2.), 7., fill);
        }
        draw(p);
    });
}

fn icon_button(ui: &mut Ui<'_>, area: Rect, ink: Ink, icon: IconName, label: &str) -> bool {
    tile(ui, area, ink, false, |p| {
        p.icon(
            icon,
            Rect::new((area.w - 17.) / 2., (area.h - 17.) / 2., 17., 17.),
            ink.text,
        );
    });
    button(ui, label, area, label).clicked()
}

fn png(encoded: &str) -> Option<Bitmap> {
    if encoded.is_empty() || encoded.len() > 512 * 1024 {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    // Only small PNGs belong in a task button. Check the IHDR before decoding.
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    if bytes.get(12..16)? != b"IHDR" || width > 256 || height > 256 {
        return None;
    }
    Bitmap::from_png(&bytes).ok()
}

#[derive(Default)]
struct Icon {
    encoded: String,
    muted: bool,
    bitmap: Option<Bitmap>,
}

impl Icon {
    fn bitmap(&mut self, task: &Task, muted: bool) -> Option<&Bitmap> {
        if self.encoded != task.icon || self.muted != muted {
            self.muted = muted;
            self.bitmap = png(&task.icon).and_then(|icon| {
                if !muted {
                    return Some(icon);
                }
                let (w, h) = icon.size();
                let mut rgba = icon.rgba().to_vec();
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    let gray = ((54 * u16::from(pixel[0])
                        + 183 * u16::from(pixel[1])
                        + 19 * u16::from(pixel[2]))
                        >> 8) as u8;
                    pixel[..3].fill(gray);
                    pixel[3] = (u16::from(pixel[3]) * 3 / 5) as u8;
                }
                Bitmap::from_rgba(w, h, rgba)
            });
            self.encoded.clone_from(&task.icon);
        }
        self.bitmap.as_ref()
    }
}

fn task_button(
    ui: &mut Ui<'_>,
    area: Rect,
    ink: Ink,
    task: &Task,
    icon: &mut Icon,
    tray: bool,
    selected: bool,
) -> Response {
    let muted = tray && !task.reachable;
    let bitmap = icon.bitmap(task, muted);
    let size = if tray { 17. } else { 24. };
    let x = ((area.w - size) / 2.).round();
    let y = ((area.h - size) / 2.).round();
    tile(ui, area, ink, task.active, |p| {
        if selected {
            p.rounded(Rect::new(0., 0., area.w, area.h), 8., ink.accent);
            p.rounded(Rect::new(2., 2., area.w - 4., area.h - 4.), 6., ink.soft);
        }
        if bitmap.is_none() {
            let rect = Rect::new(x, y, size, size);
            if muted {
                p.icon(IconName::BellOff, rect, ink.muted.alpha(0.65));
            } else if let Some(glyph) = task
                .title
                .graphemes(true)
                .find(|unit| unit.chars().next().is_some_and(char::is_alphanumeric))
            {
                let font = Font::ui(if tray { 11. } else { 13. }).weight(FontWeight(600));
                p.rounded(rect, 5., ink.bg.mix(ink.accent, 0.16));
                center(
                    p,
                    font,
                    area.w / 2.,
                    if tray { 13. } else { 11. },
                    glyph,
                    ink.accent,
                );
            } else {
                p.icon(
                    if tray {
                        IconName::Bell
                    } else {
                        IconName::Monitor
                    },
                    rect,
                    ink.muted,
                );
            }
        }
        if !tray && task.running {
            let (w, color) = if task.active {
                (18., ink.accent)
            } else {
                (6., ink.muted)
            };
            p.rounded(Rect::new((area.w - w) / 2., area.h - 3., w, 3.), 1.5, color);
        }
    });
    if let Some(bitmap) = bitmap {
        image(ui, bitmap, area.x + x, area.y + y, size);
    }
    if muted {
        // Keep a hover target, without a hand cursor or a button role.
        ui.key(("held-icon", task.key, area.x.to_bits()), |ui| {
            ui.container(at(area)).children(|ui| {
                ui.canvas(area.w, area.h)
                    .aria_role(accesskit::Role::Image)
                    .aria_label(&task.title)
                    .paint(|_| {})
            })
        })
    } else {
        button(ui, ("app", tray, task.key), area, &task.title)
    }
}

fn change_page(page: &mut usize, count: usize, back: bool, ui: &mut Ui<'_>) {
    let delta = if back { count - 1 } else { 1 };
    *page = (*page + delta) % count;
    ui.request_repaint();
}

#[derive(Default)]
struct Pages {
    apps: usize,
    tray: usize,
    item: usize,
    first_prompt: Option<(u64, bool)>,
    active: Option<u64>,
}

pub(crate) struct Resident {
    avatar: Bitmap,
    pages: Pages,
    pub selection: Option<Selection>,
    tasks: Vec<Icon>,
    tray: Vec<Icon>,
    last_tray: Option<(u64, Rect)>,
}

impl Resident {
    pub fn new() -> Result<Self, cpui::ImageError> {
        Ok(Self {
            avatar: Bitmap::from_png(AVATAR)?,
            pages: Pages::default(),
            selection: None,
            tasks: vec![],
            tray: vec![],
            last_tray: None,
        })
    }

    pub fn cancel_tray_click(&mut self) {
        self.last_tray = None;
    }

    // Windows identifies the window, not its individual tray icons. Only
    // accept a second press on the very same live button and hit area.
    pub fn tray_double(&mut self, x: f32, y: f32) -> Option<Action> {
        let (key, rect) = self.last_tray.take()?;
        rect.contains(x, y).then_some(Action::TrayDouble(key))
    }

    pub fn draw(&mut self, ui: &mut Ui<'_>, state: &State, layout: Layout) -> Option<Action> {
        if layout.bar.is_none() || ui.input().pressed || ui.input().secondary {
            self.cancel_tray_click();
        }
        let mood = if state.prompts.is_empty() {
            &*state.mood
        } else {
            "waiting"
        };
        let ink = Ink::of(state, mood);
        let mut event = None;
        if let Some(bar) = layout.bar {
            event = ui.key("strip", |ui| self.strip(ui, state, ink, bar));
        }
        if let Some(capsule) = layout.capsule {
            event = ui.key("capsule", |ui| self.home(ui, state, ink, capsule, None));
        }
        if let Some(card) = layout.card {
            event = ui
                .key("fallback", |ui| self.card(ui, state, ink, card))
                .or(event);
        } else {
            self.pages.item = 0;
        }
        event
    }

    fn home(
        &self,
        ui: &mut Ui<'_>,
        state: &State,
        ink: Ink,
        area: Rect,
        preview: Option<&str>,
    ) -> Option<Action> {
        let over = hovered(ui, area);
        let title = state
            .prompts
            .first()
            .map(prompt_source)
            .or_else(|| state.sessions.first().map(|s| agent_name(&s.agent)))
            .filter(|s| !s.is_empty())
            .unwrap_or("Wakuwaku");
        let status = if state.preparing {
            tr(state.zh, "正在展开…", "Opening…").to_owned()
        } else if state.prompts.len() > 1 {
            format!("{} · {}", ink.label, state.prompts.len())
        } else {
            ink.label.to_owned()
        };
        let tint = if state.preparing {
            ink.accent
        } else {
            ink.status
        };
        let tiny = area.w < 100.;
        let (w, h) = (area.w, area.h);
        canvas(ui, area, |p| {
            let bg = if over {
                ink.bg.mix(ink.text, 0.09)
            } else {
                ink.bg
            };
            p.rounded(
                Rect::new(0., 0., w, h),
                h / 2.,
                if state.expanded || state.preparing {
                    ink.accent
                } else {
                    ink.edge
                },
            );
            p.rounded(Rect::new(1., 1., w - 2., h - 2.), h / 2. - 1., bg);
            if tiny {
                // The icon-only strip has room for the ellipsis, not a full label.
                if state.preparing {
                    p.icon(
                        IconName::More,
                        Rect::new((w - 22.) / 2., (h - 22.) / 2., 22., 22.),
                        tint,
                    );
                }
                return;
            }
            if state.preparing && w < 180. {
                text(p, Rect::new(37., 9., w - 49., 18.), TITLE, &status, tint);
            } else if let Some(preview) = preview.filter(|_| !state.preparing) {
                text(
                    p,
                    Rect::new(37., 9., w - 49., 18.),
                    TITLE,
                    preview,
                    ink.text,
                );
            } else {
                let label = fit(p, SMALL, &status, w - 103.);
                let x = w - 13. - p.measure(SMALL, &label);
                text(p, Rect::new(37., 9., x - 57., 18.), TITLE, title, ink.text);
                p.rounded(Rect::new(x - 12., h / 2. - 3., 6., 6.), 3., tint);
                p.text(SMALL, (x, 10.), label, tint);
            }
        });
        if !tiny || !state.preparing {
            image(ui, &self.avatar, area.x + 7., area.y + (h - 24.) / 2., 24.);
        }
        if tiny && !state.preparing {
            canvas(ui, area, |p| {
                p.rounded(Rect::new(w - 13., h - 13., 10., 10.), 5., ink.bg);
                p.rounded(Rect::new(w - 11., h - 11., 6., 6.), 3., ink.status);
            });
        }
        let hit = button(ui, "home", area, &format!("{title} · {status}"));
        if hit.secondary_clicked() {
            Some(Action::Settings)
        } else {
            hit.clicked().then_some(Action::Toggle)
        }
    }

    fn strip(&mut self, ui: &mut Ui<'_>, s: &State, ink: Ink, bar: Rect) -> Option<Action> {
        let mut event = None;
        let mut hint = None;
        let mut held_hint = None;
        let previous = self.last_tray.take();
        let row = Strip::of(bar, s);
        canvas(ui, bar, |p| {
            p.rect(Rect::new(0., 0., bar.w, bar.h), ink.bg);
            p.rect(
                Rect::new(0., if s.bottom { 0. } else { bar.h - 1. }, bar.w, 1.),
                ink.edge,
            );
        });
        tile(ui, row.start, ink, false, |p| {
            for x in [10., 22.] {
                for y in [9., 21.] {
                    p.rounded(Rect::new(x, y, 10., 10.), 1., ink.accent);
                }
            }
        });
        if button(ui, "start", row.start, tr(s.zh, "开始", "Start")).clicked() {
            event = Some(Action::Start);
        }
        let pages = s.tasks.len().div_ceil(row.per_page).max(1);
        let active = s.tasks.iter().position(|task| task.active);
        let key = active.map(|i| s.tasks[i].key);
        if key != self.pages.active {
            self.pages.active = key;
            if let Some(i) = active {
                self.pages.apps = i / row.per_page;
            }
        }
        // While navigating, follow the selected key even if focus or DPI changes.
        let selected = self.selection.and_then(|target| target.locate(s));
        let selected_title = match selected {
            Some((true, i)) => {
                self.pages.tray = i / row.tray_per_page;
                Some(s.tray[i].title.as_str())
            }
            Some((false, i)) => {
                self.pages.apps = i / row.per_page;
                Some(s.tasks[i].title.as_str())
            }
            None => None,
        };
        self.pages.apps = self.pages.apps.min(pages - 1);
        let app_start = self.pages.apps * row.per_page;
        let apps = &s.tasks[app_start..(app_start + row.per_page).min(s.tasks.len())];
        self.tasks.resize_with(apps.len(), Icon::default);
        for (i, task) in apps.iter().enumerate() {
            let hit = task_button(
                ui,
                row.task(i),
                ink,
                task,
                &mut self.tasks[i],
                false,
                selected == Some((false, app_start + i)),
            );
            if hit.clicked() {
                event = Some(Action::Task(task.key));
            }
            if hit.hovered() {
                hint = Some(task.title.as_str());
            }
        }
        if let (Some(left), Some(right)) = (row.previous, row.next) {
            if icon_button(
                ui,
                left,
                ink,
                IconName::ChevronLeft,
                tr(s.zh, "上一组应用", "Previous apps"),
            ) {
                change_page(&mut self.pages.apps, pages, true, ui);
            }
            if icon_button(
                ui,
                right,
                ink,
                IconName::ChevronRight,
                tr(s.zh, "下一组应用", "Next apps"),
            ) {
                change_page(&mut self.pages.apps, pages, false, ui);
            }
        }
        if let Some(tray) = row.tray {
            let pages = s.tray.len().div_ceil(row.tray_per_page);
            self.pages.tray = self.pages.tray.min(pages - 1);
            let start = self.pages.tray * row.tray_per_page;
            let icons = &s.tray[start..(start + row.tray_per_page).min(s.tray.len())];
            self.tray.resize_with(icons.len(), Icon::default);
            for (i, task) in icons.iter().enumerate() {
                let area = Rect::new(tray.x + i as f32 * 28., tray.y, 28., tray.h);
                let hit = task_button(
                    ui,
                    area,
                    ink,
                    task,
                    &mut self.tray[i],
                    true,
                    selected == Some((true, start + i)),
                );
                if !task.reachable {
                    if hit.hovered() {
                        held_hint = Some(format!(
                            "{} · {}",
                            tr(s.zh, "仅可查看", "View only"),
                            task.title
                        ));
                    }
                    continue;
                }
                // Reordering, paging or losing the callback retires a previous press.
                if hit.clicked() || previous == Some((task.key, area)) {
                    self.last_tray = Some((task.key, area));
                }
                if hit.clicked() || hit.secondary_clicked() {
                    event = Some(Action::Tray {
                        key: task.key,
                        right: hit.secondary_clicked(),
                    });
                }
                if hit.hovered() {
                    hint = Some(task.title.as_str());
                }
            }
            if let Some(more) = row.more {
                tile(ui, more, ink, false, |p| {
                    p.icon(IconName::More, Rect::new(3., 12., 16., 16.), ink.muted);
                });
                let label = tr(s.zh, "更多托盘图标", "More tray icons");
                let hit = button(ui, "tray-more", more, label);
                if hit.clicked() || hit.secondary_clicked() {
                    change_page(&mut self.pages.tray, pages, hit.secondary_clicked(), ui);
                }
                if hit.hovered() {
                    hint = Some(label);
                }
            }
        } else {
            self.pages.tray = 0;
            self.tray.clear();
        }
        if let Some(area) = row.settings
            && icon_button(
                ui,
                area,
                ink,
                IconName::Settings,
                tr(s.zh, "设置", "Settings"),
            )
        {
            event = Some(Action::Settings);
        }
        if let Some(area) = row.network {
            tile(ui, area, ink, false, |p| {
                for (line, y, icon) in [
                    (&s.down, 4., IconName::ArrowDown),
                    (&s.up, 20., IconName::ArrowUp),
                ] {
                    p.icon(icon, Rect::new(5., y + 1., 13., 13.), ink.accent);
                    text(
                        p,
                        Rect::new(22., y, area.w - 26., 16.),
                        VALUE,
                        line,
                        ink.muted,
                    );
                }
            });
            if button(ui, "network", area, tr(s.zh, "网络", "Network")).clicked() {
                event = Some(Action::QuickSettings);
            }
        }
        if let Some(area) = row.quick {
            tile(ui, area, ink, false, |p| {
                if let Some(level) = s.battery {
                    let (icon, color) = if s.charging {
                        (IconName::Zap, ink.accent)
                    } else {
                        let icon = if level <= 15 {
                            IconName::BatteryLow
                        } else {
                            IconName::Battery
                        };
                        let color = if s.power == Power::Saver || level <= 15 {
                            Color::hex(if s.dark { 0xffc56e } else { 0x995700 })
                        } else {
                            ink.text
                        };
                        (icon, color)
                    };
                    p.icon(icon, Rect::new(6., 10., 20., 20.), color);
                    p.text(VALUE, (31., 12.), format!("{level}%"), ink.text);
                } else {
                    p.icon(
                        IconName::VolumeHigh,
                        Rect::new(11., 10., 20., 20.),
                        ink.text,
                    );
                }
            });
            if button(ui, "quick", area, tr(s.zh, "快速设置", "Quick settings")).clicked() {
                event = Some(Action::QuickSettings);
            }
        }
        tile(ui, row.clock, ink, false, |p| {
            let w = row.clock.w;
            if row.home.w < 100.
                && let Some(title) = selected_title.filter(|s| !s.is_empty())
            {
                let label = fit(p, SMALL, title, w - 8.);
                center(p, SMALL, w / 2., 12., &label, ink.text);
                return;
            }
            if held_hint.is_some() && row.home.w < 100. {
                center(
                    p,
                    SMALL,
                    w / 2.,
                    12.,
                    tr(s.zh, "仅可查看", "View only"),
                    ink.muted,
                );
                return;
            }
            let show_date = w >= 80. && !s.date.is_empty();
            let time = VALUE.weight(FontWeight(600));
            let label = fit(p, time, &s.clock, w - 8.);
            center(
                p,
                time,
                w / 2.,
                if show_date { 4. } else { 12. },
                &label,
                ink.text,
            );
            if show_date {
                let label = fit(p, VALUE, &s.date, w - 8.);
                center(p, VALUE, w / 2., 20., &label, ink.muted);
            }
        });
        if button(ui, "clock", row.clock, &format!("{} {}", s.date, s.clock)).clicked() {
            event = Some(Action::Calendar);
        }
        self.home(
            ui,
            s,
            ink,
            row.home,
            selected_title
                .or(held_hint.as_deref())
                .or(hint)
                .filter(|s| !s.is_empty()),
        )
        .or(event)
    }

    fn card(&mut self, ui: &mut Ui<'_>, s: &State, ink: Ink, area: Rect) -> Option<Action> {
        let mut event = None;
        // Only the head may be returned to its caller. A new head takes
        // priority over the session or pending request she was previewing.
        let first = s.prompts.first().map(|p| (p.id, p.app));
        if self.pages.first_prompt != first {
            self.pages.first_prompt = first;
            self.pages.item = 0;
        }
        let count = s.prompts.len() + s.sessions.len();
        self.pages.item = self.pages.item.min(count.saturating_sub(1));
        let index = self.pages.item;
        let prompt = s.prompts.get(index);
        let queued = index > 0 && prompt.is_some();
        let session = index
            .checked_sub(s.prompts.len())
            .and_then(|i| s.sessions.get(i));
        let ink = session.map_or(ink, |row| Ink::of(s, &row.mood));
        let (source, title, detail) = match (prompt, session) {
            (Some(request), _) => (prompt_source(request), &*request.title, &*request.detail),
            (_, Some(row)) => {
                let title = if row.name.is_empty() {
                    &row.project
                } else {
                    &row.name
                };
                let detail = if row.detail.is_empty() && !row.name.is_empty() {
                    &row.project
                } else {
                    &row.detail
                };
                (agent_name(&row.agent), title.as_str(), detail.as_str())
            }
            _ => (
                "Wakuwaku",
                tr(s.zh, "等待新的会话", "Waiting for a session"),
                tr(
                    s.zh,
                    "连接的智能体开始工作后，会在这里显示。",
                    "Connected agents will appear here when active.",
                ),
            ),
        };
        let title = if title.is_empty() { ink.label } else { title };
        let detail = if prompt.is_some() && detail.is_empty() {
            tr(
                s.zh,
                "请回原应用查看完整请求。",
                "Review the full request in the original app.",
            )
        } else {
            detail
        };
        let (x, y, w, h) = (area.x, area.y, area.w, area.h);
        let mode = if s.power == Power::Saver {
            tr(s.zh, "节电模式", "Energy saver")
        } else {
            tr(s.zh, "简洁模式", "Compact view")
        };
        canvas(ui, area, |p| {
            p.rounded(Rect::new(0., 0., w, h), 18., ink.edge);
            p.rounded(Rect::new(1., 1., w - 2., h - 2.), 17., ink.bg);
            let status = fit(p, SMALL, ink.label, (w - 220.).max(0.));
            let edge = w - 90. - p.measure(SMALL, &status);
            text(
                p,
                Rect::new(47., 17., edge - 59., 18.),
                TITLE,
                source,
                ink.text,
            );
            p.text(SMALL, (edge, 18.), status, ink.status);
            p.rect(Rect::new(16., 48., w - 32., 1.), ink.edge);
            p.rounded(Rect::new(17., 65., 7., 7.), 3.5, ink.status);
            text(
                p,
                Rect::new(32., 58., w - 48., 22.),
                Font::ui(15.).weight(FontWeight(600)),
                title,
                ink.text,
            );
            text(
                p,
                Rect::new(17., 86., w - 34., 18.),
                SMALL,
                detail,
                ink.muted,
            );
            if queued {
                center(
                    p,
                    SMALL,
                    w - 77.,
                    h - 35.,
                    tr(s.zh, "请先处理第一项", "Handle item 1 first"),
                    ink.muted,
                );
            }
            if count > 1 {
                center(
                    p,
                    VALUE,
                    69.,
                    h - 35.,
                    &format!("{} / {count}", index + 1),
                    ink.muted,
                );
            } else {
                text(
                    p,
                    Rect::new(17., h - 35., 135., 18.),
                    SMALL,
                    mode,
                    ink.muted,
                );
            }
        });
        image(ui, &self.avatar, x + 15., y + 13., 24.);
        if icon_button(
            ui,
            Rect::new(x + w - 78., y + 9., 32., 32.),
            ink,
            IconName::Settings,
            tr(s.zh, "设置", "Settings"),
        ) {
            event = Some(Action::Settings);
        }
        if icon_button(
            ui,
            Rect::new(x + w - 42., y + 9., 32., 32.),
            ink,
            IconName::Close,
            tr(s.zh, "关闭", "Close"),
        ) {
            event = Some(Action::Close);
        }
        if count > 1 {
            for (left, dx, icon, label) in [
                (
                    true,
                    10.,
                    IconName::ChevronLeft,
                    tr(s.zh, "上一项", "Previous item"),
                ),
                (
                    false,
                    96.,
                    IconName::ChevronRight,
                    tr(s.zh, "下一项", "Next item"),
                ),
            ] {
                if icon_button(
                    ui,
                    Rect::new(x + dx, y + h - 44., 32., 32.),
                    ink,
                    icon,
                    label,
                ) {
                    change_page(&mut self.pages.item, count, left, ui);
                }
            }
        }
        // The short preview cannot express every approval. Hand it back to
        // the original agent without trying to answer on the user's behalf.
        let action = if let Some(request) = prompt.filter(|_| !queued) {
            Some((
                if request.app || s.power == Power::Saver {
                    tr(s.zh, "交回原应用", "Return to app")
                } else {
                    tr(s.zh, "交回终端", "Use terminal")
                },
                Action::Dismiss {
                    id: request.id,
                    app: request.app,
                },
            ))
        } else {
            session.filter(|row| row.jump).map(|row| {
                (
                    tr(s.zh, "定位会话", "Go to session"),
                    Action::Jump(row.id.clone()),
                )
            })
        };
        if let Some((label, action)) = action {
            let area = Rect::new(x + w - 138., y + h - 44., 122., 32.);
            let over = hovered(ui, area);
            canvas(ui, area, |p| {
                p.rounded(
                    Rect::new(0., 0., area.w, area.h),
                    16.,
                    ink.bg.mix(ink.accent, if over { 0.27 } else { 0.16 }),
                );
                center(
                    p,
                    SMALL.weight(FontWeight(600)),
                    area.w / 2.,
                    8.,
                    label,
                    ink.accent,
                );
            });
            let key = (prompt.map(|p| (p.id, p.app)), session.map(|s| &s.id));
            if button(ui, key, area, label).clicked() {
                event = Some(action);
            }
        }
        event
    }
}
