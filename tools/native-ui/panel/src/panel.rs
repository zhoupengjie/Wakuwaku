//! The panel only holds transient view state. The host owns the sessions,
//! approvals, power budget, adapter choice and the lifetime of her window.
#[path = "view.rs"]
mod view;

use crate::{
    behavior::{FrameWatch, Gate, Motion, QuickItem, can_perform, content_changed, layout_changed},
    native::Native,
};
use gpui::{Context, FocusHandle, Image, ImageFormat, KeyDownEvent, ScrollHandle, Window};
use gpui_renderer_d3d11::{active_adapter, present_count};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use waku_ui_client::{Action, Client, Command, Event, State};

const ICON: &[u8] = include_bytes!("../../../../src-tauri/icons/icon.png");

struct Paint {
    minimum: Option<u64>,
    deadline: Instant,
}

pub struct Panel {
    client: Client,
    state: State,
    native: Option<Native>,
    icon: Arc<Image>,
    focus: FocusHandle,
    keyboard: bool,
    cursor: Option<String>,
    list: ScrollHandle,
    detail: ScrollHandle,
    quick_scroll: ScrollHandle,
    quick_cursor: QuickItem,
    gate: Gate,
    motion: Option<Motion>,
    progress: f32,
    closing: bool,
    paint: Option<Paint>,
    frames: FrameWatch,
    next_tick: Option<Instant>,
}

impl Panel {
    pub fn new(client: Client, state: State, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let native = Native::open(window, state.rect).ok();
        let mut panel = Self {
            quick_cursor: QuickItem::current(&state),
            quick_scroll: ScrollHandle::new(),
            client,
            state,
            native,
            icon: Arc::new(Image::from_bytes(ImageFormat::Png, ICON.to_vec())),
            focus: cx.focus_handle(),
            keyboard: false,
            cursor: None,
            list: ScrollHandle::new(),
            detail: ScrollHandle::new(),
            gate: Gate::Closed,
            motion: None,
            progress: 1.,
            closing: false,
            paint: None,
            frames: FrameWatch::default(),
            next_tick: None,
        };
        if panel.native.is_none() {
            panel.failed(cx);
            return panel;
        }
        cx.observe_window_activation(window, |this, window, cx| {
            if this.keyboard && !window.is_window_active() {
                this.keyboard = false;
                this.redraw(cx);
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            // A user's Alt+F4 is a collapse request, not a renderer failure.
            weak.update(cx, |panel, cx| panel.perform(Action::Close, cx))
                .is_err()
        });
        panel.prepare(true, true, window, cx);
        panel
    }

    pub fn receive(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Command::Quit => cx.quit(),
            Command::Focus { .. } | Command::Keyboard(_) => (),
            Command::Ping(nonce) => {
                // A healthy message pump alone is not proof that a device
                // survived the most recent draw. Never draw just for a ping.
                if !self
                    .frames
                    .healthy(active_adapter(), present_count(), Instant::now())
                {
                    self.failed(cx);
                    return;
                }
                self.send(Event::Pong(nonce), cx);
            }
            Command::Update(_) if self.closing => (),
            Command::Update(state) => {
                let state = *state;
                let layout = layout_changed(&self.state, &state);
                let opening = !self.state.visible && state.visible;
                let prompt = self.state.prompts.first() != state.prompts.first()
                    || self.state.visible != state.visible;
                let redraw = layout
                    || content_changed(&self.state, &state)
                    || (state.fps != self.state.fps && self.motion.is_some());
                let page_changed = self.state.quick != state.quick || prompt;
                if state.quick
                    && (page_changed
                        || QuickItem::current(&self.state) != QuickItem::current(&state))
                {
                    self.quick_cursor = QuickItem::current(&state);
                    self.quick_scroll = ScrollHandle::new();
                }
                self.state = state;
                if page_changed
                    && self.keyboard
                    && !self.state.quick
                    && self.state.prompts.is_empty()
                    && self.selected().is_none()
                {
                    self.cursor = self.state.sessions.first().map(|s| s.id.clone());
                    self.list.scroll_to_item(0);
                }
                if layout && !matches!(self.gate, Gate::Sent) {
                    // A moved button needs the same guard as a new one.
                    self.gate = Gate::Closed;
                }
                if layout || prompt || !self.state.visible {
                    self.prepare(opening, prompt, window, cx);
                } else if redraw {
                    if let Some(paint) = &mut self.paint {
                        paint.minimum = None;
                    } else {
                        self.frames.expect(present_count(), Instant::now());
                    }
                    self.tick(true, cx);
                }
            }
        }
    }

    fn prepare(
        &mut self,
        opening: bool,
        prompt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        if prompt {
            self.gate = Gate::Closed;
            self.detail = ScrollHandle::new();
        }
        if opening || !self.state.visible {
            self.motion = self.state.visible.then(|| Motion::open(now));
            self.closing = false;
            self.progress = 1.;
        }
        if let Some(native) = &mut self.native
            && native.place(self.state.rect).is_err()
        {
            self.failed(cx);
            return;
        }
        // A synchronous WM_SIZE during an existing GPUI update cannot
        // reborrow the window. Pick up the actual client size and DPI here.
        window.bounds_changed(cx);
        self.frames.clear_pending();
        self.paint = Some(Paint {
            minimum: None,
            deadline: now + Duration::from_secs(3),
        });
        self.tick(true, cx);
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        cx.notify();
        self.request_frame();
    }

    // Hover transitions and scroll events already invalidate the GPUI view.
    // Only drive those changes, never every mouse move over an idle popup.
    fn request_frame(&self) {
        if let Some(native) = &self.native {
            native.request_frame();
        }
    }

    fn failed(&self, cx: &mut Context<Self>) {
        self.client.send(Event::Failed);
        cx.quit();
    }

    fn send(&self, event: Event, cx: &mut Context<Self>) {
        // Never act on a stale frame, especially when confirming a request.
        if matches!(&event, Event::Input(action) if *action != Action::Close)
            && !self.frames.current(active_adapter())
        {
            self.failed(cx);
            return;
        }
        if !self.client.send(event) {
            cx.quit();
        }
    }

    // Record the baseline while building the actual scene, not when a state
    // message arrived. A pending presentation of an old layout is not enough.
    fn drawing(&mut self) {
        if let Some(paint) = &mut self.paint
            && self.motion.is_none()
            && paint.minimum.is_none()
        {
            paint.minimum = Some((present_count() + 1).max(2));
        }
    }

    fn tick(&mut self, mut redraw: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut next = None;
        if let Some(motion) = self.motion {
            redraw = true;
            let (progress, after) = motion.step(now, self.state.fps);
            self.progress = progress;
            if let Some(after) = after {
                next = Some(now + after);
            } else {
                self.motion = None;
                if motion.closing {
                    self.send(Event::Input(Action::Close), cx);
                }
            }
        }

        let Some(native) = &mut self.native else {
            return;
        };
        if native.reveal(&self.state, self.progress).is_err() {
            self.failed(cx);
            return;
        }
        if let Some(paint) = &self.paint {
            let presents = present_count();
            if paint.minimum.is_some_and(|n| presents >= n) {
                let Some(adapter) = self.frames.confirm(active_adapter()) else {
                    self.failed(cx);
                    return;
                };
                let hwnd = native.handle;
                self.send(
                    Event::Painted {
                        revision: self.state.revision,
                        hwnd,
                        adapter: Some(adapter),
                        presents,
                    },
                    cx,
                );
                self.paint = None;
                if matches!(self.gate, Gate::Closed) {
                    // Begin the guard when the user can actually see this
                    // prompt. A slow first Present must not consume it.
                    self.gate = Gate::new(&self.state, now);
                }
            } else if now >= paint.deadline {
                self.failed(cx);
                return;
            } else if next.is_none() {
                redraw = true;
                if !self.state.visible {
                    native.warm_up();
                }
                next = Some(now + Duration::from_millis(40));
            }
        }
        redraw |= self.gate.expire(now);
        if let Gate::Waiting(until) = self.gate {
            next = Some(next.map_or(until, |t| t.min(until)));
        }
        if let Some(when) = next {
            self.schedule(when, cx);
        } else {
            self.next_tick = None;
        }
        if redraw {
            self.redraw(cx);
        }
    }

    // Only a finite transition, a pending handoff or a newly opened approval
    // needs a timer. Once idle she sleeps until input or a new snapshot.
    fn schedule(&mut self, when: Instant, cx: &mut Context<Self>) {
        if self.next_tick.is_some_and(|t| t <= when) {
            return;
        }
        self.next_tick = Some(when);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(when.saturating_duration_since(Instant::now()))
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.next_tick == Some(when) {
                    panel.next_tick = None;
                    panel.tick(false, cx);
                }
            });
        })
        .detach();
    }

    fn perform(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.closing || !can_perform(&self.state, &action) {
            return;
        }
        if action == Action::Close {
            self.closing = true;
            // An empty region at the end of the close motion cannot count
            // toward the host's reveal handshake, even if a frame was queued.
            self.paint = None;
            self.frames.clear_pending();
            self.motion = Some(Motion::close(Instant::now(), self.progress));
            self.tick(true, cx);
        } else {
            self.send(Event::Input(action), cx);
        }
    }

    fn detail_seen(&self) -> bool {
        self.detail.max_offset().y + self.detail.offset().y <= gpui::px(1.)
    }

    fn answer(&mut self, key: (u64, bool), decision: Option<bool>, cx: &mut Context<Self>) {
        let Some(prompt) = self.state.prompts.first() else {
            return;
        };
        if self.state.visible
            && !self.closing
            && (prompt.id, prompt.app) == key
            && (decision != Some(true) || self.detail_seen())
            && let Some(action) = self.gate.answer(prompt, decision)
        {
            self.send(Event::Input(action), cx);
            self.redraw(cx);
        }
    }

    fn use_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closing && self.state.visible && self.native.as_ref().is_some_and(Native::keyboard)
        {
            window.focus(&self.focus, cx);
            self.keyboard = true;
            if self.state.quick || !self.state.prompts.is_empty() {
                self.quick_cursor = QuickItem::current(&self.state);
                self.redraw(cx);
            } else {
                self.move_to(self.selected().unwrap_or(0), cx);
            }
        }
    }

    fn selected(&self) -> Option<usize> {
        self.state
            .sessions
            .iter()
            .position(|s| self.cursor.as_ref() == Some(&s.id))
    }

    fn move_to(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(s) = self.state.sessions.get(index) {
            self.cursor = Some(s.id.clone());
            self.list.scroll_to_item(index);
        }
        self.redraw(cx);
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.keyboard || self.closing {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if !event.is_held {
                let back = self.state.quick && self.state.prompts.is_empty();
                self.perform(
                    if back {
                        QuickItem::Back.action()
                    } else {
                        Action::Close
                    },
                    cx,
                );
            }
            cx.stop_propagation();
            return;
        }
        // A prompt has priority over any previously active page. Enter
        // never gives permission or navigates to the page underneath.
        if !self.state.prompts.is_empty() {
            let mut position = self.detail.offset();
            let limit = -self.detail.max_offset().y;
            let step = gpui::px(36.);
            let page = self.detail.bounds().size.height * 0.8;
            position.y = match key {
                "home" => gpui::px(0.),
                "end" => limit,
                "up" => position.y + step,
                "down" => position.y - step,
                "pageup" => position.y + page,
                "pagedown" => position.y - page,
                _ => return,
            }
            .clamp(limit, gpui::px(0.));
            self.detail.set_offset(position);
            self.redraw(cx);
            cx.stop_propagation();
            return;
        }
        let modifiers = &event.keystroke.modifiers;
        if key == "," && modifiers.control && !modifiers.alt && !modifiers.platform {
            if !event.is_held {
                self.perform(Action::Quick(!self.state.quick), cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.state.quick {
            let current = QuickItem::current(&self.state);
            if let Some(item) = self.quick_cursor.navigate(key, modifiers.shift, current) {
                self.quick_cursor = item;
                self.quick_scroll.scroll_to_item(match item {
                    QuickItem::Back => 0,
                    QuickItem::Full => 3,
                    _ => 1,
                });
                self.redraw(cx);
            } else if matches!(key, "enter" | "space") && !event.is_held {
                self.perform(self.quick_cursor.action(), cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.state.sessions.is_empty() {
            return;
        }
        let last = self.state.sessions.len() - 1;
        let index = self.selected().unwrap_or(0);
        match key {
            "home" => self.move_to(0, cx),
            "end" => self.move_to(last, cx),
            "down" => self.move_to((index + 1).min(last), cx),
            "up" => self.move_to(index.saturating_sub(1), cx),
            "enter" => {
                if let Some(session) = self.state.sessions.get(index)
                    && session.jump
                    && self.selected().is_some()
                {
                    self.perform(Action::Jump(session.id.clone()), cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
