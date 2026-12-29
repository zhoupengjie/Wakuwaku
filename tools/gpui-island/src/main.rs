#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
//! An independent replay of her island. It never replaces the desktop app.
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
mod replay;

use gpui::{
    Bounds, Context, FontWeight, Image, ImageFormat, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, img, point, prelude::*, px, rgb, size,
};
use replay::Replay;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use waku_desktop::island::{COMPACT_H, ISLAND};

const TOP: f32 = waku_desktop::island::TOP as f32;
const ICON: &[u8] = include_bytes!("../../../src-tauri/icons/icon.png");

#[derive(Clone, Copy)]
struct Shape {
    width: f32,
    height: f32,
    radius: f32,
}

impl Shape {
    // In logical pixels from her top middle, including rounded corners.
    #[cfg(any(target_os = "macos", test))]
    fn contains(self, x: f32, y: f32) -> bool {
        let dx = (x.abs() - self.width / 2. + self.radius).max(0.);
        let dy = ((y - self.height / 2.).abs() - self.height / 2. + self.radius).max(0.);
        dx * dx + dy * dy < self.radius * self.radius
    }

    const CLOSED: Self = Self {
        width: 166.,
        height: COMPACT_H as f32,
        radius: COMPACT_H as f32 / 2.,
    };
    const OPEN: Self = Self {
        width: 374.,
        height: 118.,
        radius: 20.,
    };
}

struct Island {
    demo: Replay,
    icon: Arc<Image>,
    hovered: bool,
    pinned: bool,
    native: platform::Native,
}

impl Island {
    fn new() -> Self {
        Self {
            demo: Replay::new(Instant::now()),
            icon: Arc::new(Image::from_bytes(ImageFormat::Png, ICON.to_vec())),
            hovered: false,
            pinned: false,
            native: platform::Native::default(),
        }
    }

    fn shape(&self) -> Shape {
        if self.hovered || self.pinned {
            Shape::OPEN
        } else {
            Shape::CLOSED
        }
    }

    fn status(&self) -> (&'static str, u32) {
        match self.demo.current["mood"].as_str() {
            Some("working") => ("运行中", 0x83bcff),
            Some("waiting") => ("等你确认", 0xffc56e),
            Some("review") => ("待审阅", 0xc8aaff),
            Some("done") => ("已完成", 0x66e6b1),
            Some("error") => ("出错", 0xff878b),
            _ => ("空闲", 0xb0bbc8),
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let check = self.native.sync(window, self.shape()).and_then(|over| {
            if over != self.hovered {
                self.hovered = over;
                self.native.sync(window, self.shape())?;
                cx.notify();
            }
            Ok(())
        });
        if let Err(err) = check {
            // Never leave an invisible click target above another app.
            eprintln!("Island window: {err}");
            cx.quit();
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = if self.demo.paused() {
            "暂停"
        } else {
            "回放"
        };
        window.set_window_title(&format!(
            "Wakuwaku GPUI · Codex · {} · {} {}/{}",
            self.status().0,
            run,
            self.demo.position,
            self.demo.len()
        ));
        self.sync(window, cx);
        cx.notify();
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
        action: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(id)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .h(px(26.))
            .px(px(11.))
            .rounded(px(13.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if primary { 0xd9e9ff } else { 0x24262c }))
            .text_color(rgb(if primary { 0x15253b } else { 0xdbe2eb }))
            .hover(move |s| s.bg(rgb(if primary { 0xffffff } else { 0x393c45 })))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                action(this, window, cx);
            }))
            .child(label)
    }
}

impl Render for Island {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shape = self.shape();
        let expanded = self.hovered || self.pinned;
        let (status, ink) = self.status();
        let current = &self.demo.current;
        let name = current["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("等待新的会话")
            .to_owned();
        let project = current["project"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Codex");
        let progress = format!(
            "{}   ·   回放 {:02} / {}",
            project,
            self.demo.position,
            self.demo.len()
        );

        let header = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.))
            .child(img(self.icon.clone()).size(px(23.)).flex_shrink_0())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Codex"),
            )
            .child(div().flex_1())
            .child(div().size(px(6.)).rounded_full().bg(rgb(ink)))
            .child(div().text_size(px(12.)).text_color(rgb(ink)).child(status))
            .when(expanded, |row| {
                row.child(div().w(px(4.)))
                    .child(self.button(
                        "pin",
                        if self.pinned {
                            "取消固定"
                        } else {
                            "固定"
                        },
                        false,
                        |this, w, cx| {
                            this.pinned = !this.pinned;
                            this.refresh(w, cx);
                        },
                        cx,
                    ))
                    .child(self.button("close", "关闭", false, |_, _, cx| cx.quit(), cx))
            });

        let pill = div()
            .id("island")
            .flex()
            .flex_col()
            .justify_center()
            .w(px(shape.width))
            .h(px(shape.height))
            .rounded(px(shape.radius))
            .bg(rgb(0x101115))
            .border_1()
            .border_color(rgb(0x42464f))
            .text_color(rgb(0xf5f7fb))
            .pl(px(if expanded { 16. } else { 6. }))
            .pr(px(if expanded { 16. } else { 12. }))
            .on_hover(cx.listener(|this, inside, w, cx| {
                this.hovered = *inside;
                this.sync(w, cx);
                cx.notify();
            }))
            .child(header)
            .when(expanded, |panel| {
                panel
                    .gap(px(7.))
                    .child(
                        div().flex().items_center().h(px(21.)).w_full().child(
                            div()
                                .truncate()
                                .text_size(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0xa8b2c0))
                                    .child(progress),
                            )
                            .child(div().flex_1())
                            .child(self.button(
                                "pause",
                                if self.demo.paused() {
                                    "继续"
                                } else {
                                    "暂停"
                                },
                                false,
                                |this, w, cx| {
                                    this.demo.toggle(Instant::now());
                                    this.refresh(w, cx);
                                },
                                cx,
                            ))
                            .child(self.button(
                                "next",
                                "下一步",
                                true,
                                |this, w, cx| {
                                    this.demo.step_once(Instant::now());
                                    this.refresh(w, cx);
                                },
                                cx,
                            )),
                    )
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(TOP))
            .child(pill)
    }
}

fn main() {
    gpui_platform::application().run(|cx| {
        let Some(display) = cx.primary_display() else {
            eprintln!("No primary display");
            cx.quit();
            return;
        };
        #[cfg(target_os = "macos")]
        let screen = display.visible_bounds();
        #[cfg(not(target_os = "macos"))]
        let screen = display.bounds();
        let extent = size(px(ISLAND.0 as f32), px(ISLAND.1 as f32));
        let origin = point(
            screen.origin.x + (screen.size.width - extent.width) / 2.,
            screen.origin.y,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
                size: extent,
            })),
            display_id: Some(display.id()),
            kind: WindowKind::PopUp,
            titlebar: None,
            window_background: WindowBackgroundAppearance::Transparent,
            focus: false,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opening = cx.open_window(options, |window, cx| {
            if let Some(specs) = window.gpu_specs() {
                println!(
                    "GPUI renderer: {} (software: {})",
                    specs.device_name, specs.is_software_emulated
                );
            }
            cx.new(|cx| {
                let mut island = Island::new();
                island.refresh(window, cx);
                island
            })
        });
        cx.spawn(async move |cx| {
            let handle = match opening.await {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("Could not open her island: {e:#}");
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            let mut wait = 120;
            loop {
                // A foreground tool may outlive a full-screen window. Keep
                // checking while hidden, without requesting idle frame draws.
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                if handle
                    .update(cx, |island, window, cx| {
                        wait = if cfg!(target_os = "macos") {
                            50
                        } else if island.hovered {
                            100
                        } else {
                            350
                        };
                        if island.demo.tick(Instant::now()) {
                            island.refresh(window, cx);
                        } else {
                            island.sync(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::Shape;
    #[test]
    fn the_corners_and_space_around_the_island_are_empty() {
        for shape in [Shape::CLOSED, Shape::OPEN] {
            let edge = shape.width / 2.;
            assert!(shape.contains(0., 1.));
            assert!(shape.contains(edge - 1., shape.height / 2.));
            assert!(!shape.contains(-edge + 1., 1.));
            assert!(!shape.contains(edge - 1., shape.height - 1.));
            assert!(!shape.contains(0., shape.height + 1.));
        }
        assert!(!Shape::CLOSED.contains(0., 70.));
        assert!(Shape::OPEN.contains(0., 70.));
    }
}
