//! A short native settings page. The host chooses where she actually lives
//! and whether to load her classic settings after an explicit request.
use super::{Panel, Theme, glyph, row, text, viewport};
use crate::behavior::QuickItem::{self, Back, Bar, Bottom, Full, Top};
use gpui::{Context, Div, FontWeight, Role, Stateful, div, prelude::*, px, rgb};
use waku_ui_client::Power;

fn label(item: QuickItem, t: Theme) -> &'static str {
    match item {
        Back => t.t("返回会话", "Sessions"),
        Bar => t.t("底部任务栏", "Bottom taskbar"),
        Top => t.t("顶部灵动岛", "Top island"),
        Bottom => t.t("底部灵动岛", "Bottom island"),
        Full => t.t("完整设置", "Full settings"),
    }
}

// Each thumbnail shows the edge the user is about to choose. Her current
// location also has a checkmark so it is recognizable without color.
fn preview(item: QuickItem, ink: u32, t: Theme) -> Div {
    let strip = div().absolute().bg(rgb(ink)).rounded_full();
    let strip = match item {
        Bar => strip.left(px(3.)).right(px(3.)).bottom(px(3.)).h(px(5.)),
        Top => strip.left(px(16.)).top(px(4.)).w(px(21.)).h(px(6.)),
        _ => strip.left(px(16.)).bottom(px(4.)).w(px(21.)).h(px(6.)),
    };
    div()
        .relative()
        .flex_shrink_0()
        .w(px(55.))
        .h(px(34.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(ink))
        .bg(rgb(t.base))
        .child(strip)
}

impl Panel {
    fn quick_button(&self, item: QuickItem, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = match item {
            Back => "quick-back",
            Bar => "home-taskbar",
            Top => "home-top",
            Bottom => "home-bottom",
            Full => "full-settings",
        };
        let selected = QuickItem::current(&self.state) == item;
        let focused = self.keyboard && self.quick_cursor == item;
        div()
            .id(id)
            .role(Role::Button)
            .accessibility_id(id)
            .aria_label(label(item, t))
            .when(selected, |d| {
                d.aria_description(t.t("当前停靠位置", "Current dock position"))
            })
            .flex()
            .items_center()
            .cursor_pointer()
            .rounded(px(12.))
            .min_w(px(0.))
            .border_1()
            .border_color(rgb(if focused {
                t.blue
            } else if selected {
                t.tint
            } else {
                t.card
            }))
            .bg(rgb(if selected { t.tint } else { t.card }))
            .text_color(rgb(if selected || focused { t.blue } else { t.ink }))
            .on_hover(cx.listener(|this, _, _, _| this.request_frame()))
            .hover(move |d| {
                d.bg(rgb(t.over))
                    .border_color(rgb(if focused { t.blue } else { t.border }))
            })
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                // Her footprint can change under a double click when a
                // short session panel opens settings above the taskbar.
                if event.click_count() == 1 {
                    this.perform(item.action(), cx);
                }
            }))
    }

    fn positions(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let current = QuickItem::current(&self.state);
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_shrink_0()
            .child(
                row()
                    .h(px(20.))
                    .child(text(13., t.quiet).child(t.t("停靠位置", "Dock position")))
                    .child(div().flex_1())
                    .when(self.keyboard, |d| {
                        d.child(text(12., t.quiet).truncate().child(t.t(
                            "Tab 选择    Enter 确认    Esc 返回",
                            "Tab Select    Enter Apply    Esc Back",
                        )))
                    }),
            )
            .child(
                row()
                    .h(px(82.))
                    .gap(px(8.))
                    .children([Bar, Top, Bottom].into_iter().map(|item| {
                        let selected = item == current;
                        let ink = if selected { t.blue } else { t.quiet };
                        self.quick_button(item, t, cx)
                            .relative()
                            .flex_1()
                            .flex_col()
                            .h_full()
                            .justify_center()
                            .gap(px(7.))
                            .child(preview(item, ink, t))
                            .child(
                                text(13., if selected { t.blue } else { t.ink })
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(label(item, t)),
                            )
                            .when(selected, |d| {
                                d.child(
                                    glyph("\u{e73e}", 11.)
                                        .absolute()
                                        .top(px(8.))
                                        .right(px(8.))
                                        .text_color(rgb(t.blue)),
                                )
                            })
                    })),
            )
    }

    fn power_card(&self, t: Theme) -> Div {
        let mode = match self.state.power {
            Power::Normal if self.state.battery.is_some() => t.t("已接电", "Plugged in"),
            Power::Normal => t.t("标准模式", "Standard"),
            Power::Battery => t.t("使用电池", "On battery"),
            Power::Saver => t.t("节电模式", "Energy saver"),
        };
        let supply = match self.state.battery {
            Some(percent) => format!("{mode}  ·  {percent}%"),
            None => mode.to_owned(),
        };
        let ceiling = match self.state.fps {
            0 => t.t("动画已关闭", "Animations off").to_owned(),
            fps if t.zh => format!("{fps} 帧/秒"),
            fps => format!("{fps} FPS"),
        };
        let pair = |caption: &'static str, value: String| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(text(12., t.quiet).truncate().child(caption))
                .child(
                    text(14., t.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(value),
                )
        };
        row()
            .h(px(72.))
            .flex_shrink_0()
            .gap(px(16.))
            .px(px(15.))
            .rounded(px(12.))
            .bg(rgb(t.card))
            .child(pair(t.t("电源策略", "Power mode"), supply))
            .child(div().w(px(1.)).h(px(34.)).bg(rgb(t.border)))
            .child(pair(t.t("动画帧率上限", "Animation limit"), ceiling))
    }

    pub(super) fn quick(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let warning = t.t("将切换到经典界面", "Switches to the classic interface");
        let back = self
            .quick_button(Back, t, cx)
            .h(px(30.))
            .px(px(11.))
            .gap(px(6.))
            .child(glyph("\u{e72b}", 12.))
            .child(text(12., t.ink).child(label(Back, t)));
        let full = self
            .quick_button(Full, t, cx)
            .h(px(66.))
            .flex_shrink_0()
            .aria_description(warning)
            .px(px(15.))
            .gap(px(12.))
            .child(glyph("\u{e713}", 18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .min_w(px(0.))
                    .flex_1()
                    .child(
                        text(14., t.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .child(label(Full, t)),
                    )
                    .child(text(12., t.amber).child(warning)),
            )
            .child(glyph("\u{e76c}", 12.));
        let page = div()
            .id("quick-settings")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .gap(px(12.))
            .track_scroll(&self.quick_scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|this, _, _, _| this.request_frame()))
            .child(
                row()
                    .h(px(32.))
                    .flex_shrink_0()
                    .child(
                        text(16., t.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t.t("快速设置", "Quick settings")),
                    )
                    .child(div().flex_1())
                    .child(back),
            )
            .child(self.positions(t, cx))
            .child(self.power_card(t))
            .child(full);
        viewport(page, &self.quick_scroll, t)
    }
}
