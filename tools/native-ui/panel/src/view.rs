//! Views consume the host's prepared, plain-text labels. No local discovery
//! of agent state, command execution, or approval policy belongs here.
#[path = "quick.rs"]
mod quick;

use super::{Action, Gate, Panel};
use crate::native::CORNER;
use gpui::{
    AnyElement, Context, Div, FontWeight, Render, Role, ScrollHandle, Window, canvas, div, fill,
    img, prelude::*, px, rgb, rgba,
};
use waku_ui_client::{Power, Prompt, Session, agent_name};

#[derive(Clone, Copy)]
struct Theme {
    zh: bool,
    dark: bool,
    base: u32,
    border: u32,
    ink: u32,
    quiet: u32,
    card: u32,
    over: u32,
    tint: u32,
    blue: u32,
    amber: u32,
}

impl Theme {
    fn new(zh: bool, dark: bool) -> Self {
        if dark {
            Self {
                zh,
                dark,
                base: 0x15181f,
                border: 0x363d49,
                ink: 0xf3f6fb,
                quiet: 0xa8b3c3,
                card: 0x212630,
                over: 0x2d3542,
                tint: 0x233754,
                blue: 0x9ec9ff,
                amber: 0xffca74,
            }
        } else {
            Self {
                zh,
                dark,
                base: 0xf8f9fc,
                border: 0xdce1e9,
                ink: 0x19212e,
                quiet: 0x586477,
                card: 0xeff2f7,
                over: 0xe3e8f1,
                tint: 0xe1eeff,
                blue: 0x195eb0,
                amber: 0x925407,
            }
        }
    }

    fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        if self.zh { zh } else { en }
    }

    fn mood(self, mood: &str) -> (&'static str, u32) {
        match mood {
            "working" => (self.t("运行中", "Working"), self.blue),
            "waiting" => (self.t("等你回复", "Waiting"), self.amber),
            "review" => (
                self.t("待审阅", "Review"),
                if self.dark { 0xc6acff } else { 0x6541aa },
            ),
            "done" => (
                self.t("已完成", "Done"),
                if self.dark { 0x70dbb8 } else { 0x137052 },
            ),
            "error" => (
                self.t("出错了", "Error"),
                if self.dark { 0xff969f } else { 0xb62b47 },
            ),
            _ => (self.t("空闲", "Idle"), self.quiet),
        }
    }
}

fn glyph(s: &'static str, size: f32) -> Div {
    div()
        .flex_shrink_0()
        .font_family("Segoe MDL2 Assets")
        .text_size(px(size))
        .line_height(px(size))
        .child(s)
}

fn row() -> Div {
    div().flex().items_center().w_full()
}

fn text(size: f32, ink: u32) -> Div {
    div()
        .text_color(rgb(ink))
        .text_size(px(size))
        .line_height(px(size + 7.))
}

// Read the offset during paint, after this frame's layout has clamped it.
// Neither scrolling nor changing list length needs an extra animation timer.
fn viewport(content: impl IntoElement, handle: &ScrollHandle, t: Theme) -> Div {
    let scroll = handle.clone();
    let thumb = canvas(
        |_, _, _| (),
        move |mut track, _, window, _| {
            let travel = scroll.max_offset().y.as_f32();
            let height = track.size.height.as_f32();
            if travel <= 1. || height <= 0. {
                return;
            }
            let length = (height * height / (height + travel)).max(16.).min(height);
            let fraction = (-scroll.offset().y.as_f32() / travel).clamp(0., 1.);
            track.origin.y += px((height - length) * fraction);
            track.size.height = px(length);
            window.paint_quad(fill(track, rgba((t.quiet << 8) | 0x88)).corner_radii(px(2.)));
        },
    )
    .absolute()
    .top(px(5.))
    .bottom(px(5.))
    .w(px(3.))
    .right(px(3.));
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .child(content)
        .child(thumb)
}

enum Control {
    Keyboard,
    Host(Action),
    Reply((u64, bool), Option<bool>),
}

impl Panel {
    fn header(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let asking = !self.state.prompts.is_empty();
        let quick = self.state.quick && !asking;
        let controls = [
            (
                "keyboard",
                "\u{e765}",
                t.t("键盘操作", "Use keyboard"),
                Control::Keyboard,
            ),
            (
                "settings",
                "\u{e713}",
                if quick {
                    t.t("返回会话", "Back to sessions")
                } else {
                    t.t("快速设置", "Quick settings")
                },
                Control::Host(Action::Quick(!quick)),
            ),
            (
                "close",
                "\u{e8bb}",
                t.t("收起", "Close"),
                Control::Host(Action::Close),
            ),
        ];
        row()
            .h(px(38.))
            .flex_shrink_0()
            .gap(px(4.))
            .child(img(self.icon.clone()).size(px(28.)).flex_shrink_0())
            .child(
                text(16., t.ink)
                    .ml(px(5.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child("Wakuwaku"),
            )
            .child(div().flex_1())
            .children(controls.into_iter().map(|(id, icon, label, action)| {
                let active = (matches!(action, Control::Keyboard) && self.keyboard)
                    || (id == "settings" && quick);
                let disabled = id == "settings" && asking;
                div()
                    .id(id)
                    .role(Role::Button)
                    .accessibility_id(id)
                    .aria_label(label)
                    .size(px(32.))
                    .rounded(px(10.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(if active { t.blue } else { t.quiet }))
                    .when(active, |d| d.bg(rgb(t.tint)))
                    .when(disabled, |d| d.opacity(0.35))
                    .when(!disabled, |d| {
                        d.cursor_pointer()
                            .on_hover(cx.listener(|this, _, _, _| this.request_frame()))
                            .hover(move |d| d.bg(rgb(t.over)).text_color(rgb(t.ink)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.click(&action, window, cx);
                            }))
                    })
                    .child(glyph(icon, if id == "close" { 13. } else { 16. }))
            }))
    }

    fn click(&mut self, control: &Control, window: &mut Window, cx: &mut Context<Self>) {
        match control {
            Control::Keyboard => self.use_keyboard(window, cx),
            Control::Host(action) => self.perform(action.clone(), cx),
            Control::Reply(key, decision) => self.answer(*key, *decision, cx),
        }
    }

    fn empty(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        // The last session may finish while a one-row panel is still open.
        let height = self.state.rect.h as f32 / self.state.scale;
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .flex_1()
            .min_h(px(0.))
            .gap(px(8.))
            .overflow_hidden()
            .when(height >= 302., |d| {
                d.child(
                    div()
                        .size(px(52.))
                        .flex_shrink_0()
                        .rounded(px(17.))
                        .bg(rgb(t.tint))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(t.blue))
                        .child(glyph("\u{e8f2}", 24.)),
                )
            })
            .child(
                text(17., t.ink)
                    .mt(px(4.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.t("等待新的会话", "Ready for a new session")),
            )
            .when(height >= 244., |d| {
                d.child(text(13., t.quiet).text_center().max_w(px(305.)).child(t.t(
                    "连接编程助手后，可以在这里查看任务进度。",
                    "Connect a coding agent to see its progress here.",
                )))
            })
            .child(
                div()
                    .id("connect")
                    .role(Role::Button)
                    .accessibility_id("connect")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .mt(px(8.))
                    .rounded(px(10.))
                    .h(px(33.))
                    .px(px(16.))
                    .bg(rgb(t.card))
                    .on_hover(cx.listener(|this, _, _, _| this.request_frame()))
                    .hover(move |d| d.bg(rgb(t.over)))
                    .on_click(cx.listener(|this, _, _, cx| this.perform(Action::Quick(true), cx)))
                    .child(
                        text(13., t.blue)
                            .font_weight(FontWeight::MEDIUM)
                            .child(t.t("快速设置", "Quick settings")),
                    ),
            )
    }

    fn session(
        &self,
        index: usize,
        session: &Session,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (status, color) = t.mood(&session.mood);
        let agent = agent_name(&session.agent);
        let name = [session.name.as_str(), &session.project]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(agent);
        let details = [agent, &session.project, &session.detail]
            .into_iter()
            .filter(|v| !v.is_empty() && *v != name)
            .collect::<Vec<_>>()
            .join("  ·  ");
        let selected = self.keyboard && self.cursor.as_ref() == Some(&session.id);
        let key = session.id.clone();
        row()
            .id(("session", index))
            .h(px(58.))
            .flex_shrink_0()
            .rounded(px(12.))
            .px(px(12.))
            .gap(px(9.))
            .bg(rgb(if selected { t.tint } else { t.card }))
            .when(selected, |d| d.border_1().border_color(rgb(t.blue)))
            .when(session.jump, |d| {
                d.role(Role::Button)
                    .aria_label(format!("{name}  {details}  {status}"))
                    .cursor_pointer()
                    .on_hover(cx.listener(|this, _, _, _| this.request_frame()))
                    .hover(move |d| d.bg(rgb(t.over)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.perform(Action::Jump(key.clone()), cx)
                    }))
            })
            .child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(rgb(color)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        text(14., t.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .when(!details.is_empty(), |d| {
                        d.child(text(12., t.quiet).truncate().child(details))
                    }),
            )
            .child(text(12., color).flex_shrink_0().child(status))
            .when(session.jump, |d| {
                d.child(glyph("\u{e76c}", 11.).text_color(rgb(t.quiet)))
            })
            .into_any_element()
    }

    fn sessions(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let sessions = &self.state.sessions;
        let busy = sessions.iter().filter(|s| s.mood == "working").count();
        let mut list = div().flex().flex_col().gap(px(9.)).flex_1().min_h(px(0.));
        if sessions.is_empty() {
            return list.child(self.empty(t, cx));
        }
        list = list.child(
            row()
                .h(px(23.))
                .gap(px(8.))
                .flex_shrink_0()
                .child(
                    text(14., t.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t.t("会话", "Sessions")),
                )
                .child(
                    text(12., t.quiet)
                        .bg(rgb(t.card))
                        .px(px(7.))
                        .rounded_full()
                        .child(sessions.len().to_string()),
                )
                .child(div().flex_1())
                .when(busy > 0, |d| {
                    d.child(text(12., t.blue).child(if t.zh {
                        format!("{busy} 个进行中")
                    } else {
                        format!("{busy} running")
                    }))
                }),
        );
        list.child(viewport(
            div()
                .id("sessions")
                .flex()
                .flex_col()
                .gap(px(5.))
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .track_scroll(&self.list)
                .on_scroll(cx.listener(|this, _, _, _| this.request_frame()))
                .children(
                    sessions
                        .iter()
                        .enumerate()
                        .map(|(i, s)| self.session(i, s, t, cx)),
                ),
            &self.list,
            t,
        ))
    }

    fn footer(&self, t: Theme) -> Div {
        let power = match self.state.power {
            Power::Normal => t.t("已接电", "Plugged in"),
            Power::Battery => t.t("使用电池", "On battery"),
            Power::Saver => t.t("节电模式", "Energy saver"),
        };
        let battery = self.state.battery.map(|n| format!("{n}%  ·  {power}"));
        let hint = if self.keyboard && !self.state.sessions.is_empty() {
            t.t(
                "↑↓ 选择    Enter 前往    Ctrl+, 设置",
                "↑↓ Select    Enter Open    Ctrl+, Settings",
            )
        } else if self.keyboard {
            t.t("Ctrl+, 设置    Esc 收起", "Ctrl+, Settings    Esc Close")
        } else if self.state.sessions.iter().any(|s| s.jump) {
            t.t("点击会话前往窗口", "Click a session to switch windows")
        } else {
            ""
        };
        row()
            .flex_shrink_0()
            .min_h(px(23.))
            .gap(px(8.))
            .when_some(battery, |d, label| {
                d.child(text(12., t.quiet).flex_shrink_0().child(label))
            })
            .child(div().flex_1())
            .child(text(12., t.quiet).truncate().child(hint))
    }

    fn prompt(&self, prompt: &Prompt, t: Theme, cx: &mut Context<Self>) -> Div {
        let n = self.state.prompts.len();
        let source = if prompt.app {
            format!("{}  ·  {}", t.t("外部应用", "External app"), prompt.source)
        } else {
            format!(
                "{}  ·  {}",
                t.t("编程助手", "Coding agent"),
                agent_name(&prompt.source)
            )
        };
        let more = !self.detail_seen();
        let mut choices = vec![(
            "return",
            if prompt.app {
                t.t("交回应用", "Back to app")
            } else {
                t.t("交回终端", "Use terminal")
            },
            None,
        )];
        if prompt.actionable {
            choices.push(("deny", t.t("拒绝", "Deny"), Some(false)));
            choices.push(("allow", t.t("允许", "Allow"), Some(true)));
        }
        let key = (prompt.id, prompt.app);
        let mut actions = row().gap(px(8.)).flex_shrink_0().h(px(38.));
        for (id, label, decision) in choices {
            let control = Control::Reply(key, decision);
            let primary = decision == Some(true);
            let enabled = matches!(self.gate, Gate::Ready) && !(primary && more);
            let button =
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .accessibility_id(id)
                    .flex()
                    .justify_center()
                    .items_center()
                    .h(px(35.))
                    .rounded(px(10.))
                    .px(px(14.))
                    .bg(rgb(if primary { t.blue } else { t.card }))
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_hover(cx.listener(|this, _, _, _| this.request_frame()))
                            .hover(move |d| {
                                if primary {
                                    d.opacity(0.88)
                                } else {
                                    d.bg(rgb(t.over))
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.click(&control, window, cx)
                            }))
                    })
                    .child(
                        text(13., if primary { t.base } else { t.ink })
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    );
            actions = actions.child(button);
            if decision.is_none() {
                actions = actions.child(div().flex_1());
            }
        }
        let hint = if matches!(self.gate, Gate::Sent) {
            t.t("已发送", "Sent")
        } else if !prompt.actionable {
            t.t(
                "请回到原应用查看完整请求并处理。",
                "Review and respond in the original app.",
            )
        } else if more {
            t.t(
                "请向下滚动，查看完整请求。",
                "Scroll down to review the full request.",
            )
        } else {
            t.t(
                "仅在确认请求内容后允许。",
                "Allow only if you trust this request.",
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_h(px(0.))
            .child(
                row()
                    .gap(px(8.))
                    .h(px(24.))
                    .flex_shrink_0()
                    .child(glyph("\u{ea18}", 16.).text_color(rgb(t.amber)))
                    .child(
                        text(15., t.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t.t("等你确认", "Needs your attention")),
                    )
                    .child(div().flex_1())
                    .when(n > 1, |d| {
                        d.child(text(12., t.quiet).child(format!("1 / {n}")))
                    }),
            )
            .child(viewport(
                div()
                    .id("request")
                    .bg(rgb(t.card))
                    .rounded(px(13.))
                    .flex_1()
                    .min_h(px(0.))
                    .p(px(13.))
                    .overflow_y_scroll()
                    .track_scroll(&self.detail)
                    .on_scroll(cx.listener(|this, _, _, cx| this.redraw(cx)))
                    .child(text(13., t.blue).w_full().whitespace_normal().child(source))
                    .child(
                        text(15., t.ink)
                            .mt(px(6.))
                            .w_full()
                            .whitespace_normal()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(prompt.title.clone()),
                    )
                    .child(
                        text(13., t.ink)
                            .mt(px(8.))
                            .w_full()
                            .whitespace_normal()
                            .font_family("Consolas")
                            .child(prompt.detail.clone()),
                    ),
                &self.detail,
                t,
            ))
            .child(text(12., t.quiet).flex_shrink_0().child(hint))
            .child(actions)
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawing();
        let t = Theme::new(self.state.zh, self.state.dark);
        let card = div()
            .id("panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(CORNER))
            .border_1()
            .border_color(rgb(t.border))
            .bg(rgb(t.base))
            .text_color(rgb(t.ink))
            .font_family(t.t("Microsoft YaHei UI", "Segoe UI"))
            .px(px(16.))
            .py(px(12.))
            .gap(px(10.))
            .child(self.header(t, cx))
            .child(div().h(px(1.)).w_full().flex_shrink_0().bg(rgb(t.border)));
        let card = if let Some(prompt) = self.state.prompts.first() {
            card.child(self.prompt(prompt, t, cx))
        } else if self.state.quick {
            card.child(self.quick(t, cx))
        } else {
            card.child(self.sessions(t, cx)).child(self.footer(t))
        };
        card.opacity(0.58 + self.progress * 0.42)
    }
}
