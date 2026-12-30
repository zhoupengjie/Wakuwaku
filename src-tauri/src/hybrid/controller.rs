//! Serialize lifecycle transitions here. The main thread never reads a pipe,
//! a losing candidate cannot mutate business state, and a screen move never
//! requires restarting the hooks or changing a system graphics preference.
use super::{power, scene, worker::Worker, Bridge, Message};
use crate::{commands, island, taskbar, Shared};
use std::{
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError},
        Arc,
    },
    time::{Duration, Instant},
};
use waku_desktop::{
    hybrid::{
        Action, Adapter, Budget, Decision, Event, Handoff, Layout, Prompt, Role, State, Supply,
    },
    screen::Area,
};
use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::WindowFromPoint};

mod compose;
mod input;
mod output;

struct Candidate {
    worker: Worker,
    handoff: Handoff,
}

pub(super) struct Controller<'a> {
    sh: &'a Arc<Shared>,
    bridge: &'a Bridge,
    base: PathBuf,
    resident: Option<Worker>,
    panel: Option<Worker>,
    candidate: Option<Candidate>,
    shell: scene::Shell,
    traffic: scene::Traffic,
    sequence: u64,
    power: Supply,
    output: Option<Adapter>,
    area: Option<Area>,
    budget: Option<Budget>,
    display: output::Display,
    retry_exit: bool,
    next_net: Instant,
    next_power: Instant,
    next_clock: Instant,
    quick: bool,
    quiet: bool,
    expanded: bool,
    fallback: bool,
    backoff: Option<Instant>,
    prompt: Option<(Prompt, Instant)>,
    failed: bool,
    keep_explorer: bool,
}

impl<'a> Controller<'a> {
    pub(super) fn new(sh: &'a Arc<Shared>, bridge: &'a Bridge, base: PathBuf) -> Self {
        let now = Instant::now();
        Self {
            sh,
            bridge,
            base,
            resident: None,
            panel: None,
            candidate: None,
            shell: scene::Shell::default(),
            traffic: scene::Traffic::default(),
            sequence: 0,
            power: Supply::default(),
            budget: None,
            output: None,
            area: None,
            display: output::Display::default(),
            retry_exit: false,
            next_net: now,
            next_power: now,
            next_clock: now,
            quick: false,
            quiet: sh.is_quiet(),
            expanded: false,
            fallback: false,
            backoff: None,
            prompt: None,
            failed: false,
            keep_explorer: false,
        }
    }

    fn dirty(&self) {
        self.bridge.dirty.store(true, Ordering::Release);
    }

    fn close(&mut self) {
        if self.expanded {
            super::press::watch(self.sh, false);
        }
        self.display.invalidate();
        self.expanded = false;
        self.quick = false;
        self.fallback = false;
        self.bridge.handles[1].store(0, Ordering::Release);
        self.candidate = None;
        self.panel = None;
        self.dirty();
    }

    fn begin(&mut self) {
        if !self.expanded {
            super::press::watch(self.sh, true);
        }
        self.expanded = true;
        self.display.invalidate();
        self.dirty();
    }

    fn unavailable(&mut self, cause: &str) {
        self.candidate = None;
        self.backoff = Some(Instant::now() + Duration::from_secs(30));
        self.fallback = self.panel.is_none();
        self.sh.log(&format!(
            "native UI: panel {cause}, {}",
            if self.fallback {
                "resident fallback"
            } else {
                "retaining live panel"
            }
        ));
        self.dirty();
    }

    fn lost(&mut self, id: u64) {
        if self.candidate.as_ref().is_some_and(|c| c.worker.id == id) {
            self.unavailable("not ready");
        } else if self.panel.as_ref().is_some_and(|p| p.id == id) {
            self.bridge.handles[1].store(0, Ordering::Release);
            let previous = self.panel.take().and_then(|p| p.target);
            if self.candidate.is_some()
                || (self.output.is_some() && self.output != previous && self.backoff.is_none())
            {
                // A lost device only invalidates its own worker. Do not tear
                // down the healthy replacement or put the new GPU in backoff.
                self.fallback = true;
                self.sh
                    .log("native UI: old panel lost during handoff, retaining candidate");
                self.dirty();
            } else {
                self.unavailable("unresponsive");
            }
        } else if self.resident.as_ref().is_some_and(|r| r.id == id) {
            self.sh.log(
                "native UI: resident lost, returning Explorer's strip and resuming classic UI",
            );
            self.failed = true;
        }
    }

    fn respond(&mut self, id: u64, event: Event) {
        match event {
            Event::Failed => self.lost(id),
            Event::Pong(n) => {
                let live = [&mut self.resident, &mut self.panel]
                    .into_iter()
                    .flatten()
                    .find(|w| w.id == id);
                if let Some(w) = live {
                    if w.state.visible
                        && w.awaiting_layout.is_none()
                        && !w.validate(w.hwnd, Some(w.state.rect))
                    {
                        self.lost(id);
                    } else {
                        w.pong(n);
                    }
                }
            }
            Event::Input(action) => self.input(id, action),
            Event::Painted {
                revision,
                hwnd,
                adapter,
                presents,
            } => {
                if let Some(r) = self.resident.as_mut().filter(|r| r.id == id) {
                    if revision < r.layout_revision {
                        return;
                    }
                    if revision > r.state.revision
                        || !r.validate(hwnd, r.state.visible.then_some(r.state.rect))
                    {
                        self.sh
                            .log("native UI: invalid resident window or placement");
                        self.lost(id);
                        return;
                    }
                    r.awaiting_layout = None;
                    r.hwnd = hwnd;
                    self.bridge.handles[0].store(hwnd, Ordering::Release);
                    if r.state.visible && island::is_shown(self.sh) {
                        self.sh.log(&format!(
                            "native UI: resident ready, taskbar={}, rect={:?}",
                            r.state.taskbar, r.state.rect
                        ));
                        if !self.publish_resident() {
                            self.keep_explorer = true;
                            self.dirty();
                        }
                    }
                    return;
                }
                if let Some(p) = self.panel.as_mut().filter(|p| p.id == id) {
                    if revision < p.layout_revision {
                        return;
                    }
                    if revision > p.state.revision
                        || p.target != adapter
                        || !p.validate(hwnd, Some(p.state.rect))
                    {
                        self.lost(id);
                    } else {
                        p.awaiting_layout = None;
                    }
                    return;
                }
                let Some(c) = self.candidate.as_mut().filter(|c| c.worker.id == id) else {
                    return;
                };
                if revision < c.worker.layout_revision {
                    return;
                }
                let bounds = c.worker.state.visible.then_some(c.worker.state.rect);
                if !c.worker.validate(hwnd, bounds) {
                    self.unavailable("invalid window");
                    return;
                }
                match c.handoff.confirm(revision, hwnd, adapter, presents) {
                    Decision::Ignore => (),
                    Decision::Reject => self.unavailable("device or frame mismatch"),
                    Decision::Reveal => {
                        c.worker.hwnd = hwnd;
                        c.worker.target = adapter;
                        let mut scene = c.worker.state.clone();
                        scene.visible = true;
                        if c.worker.update(scene, &mut self.sequence) {
                            c.handoff.expect(c.worker.state.revision);
                        } else {
                            self.unavailable("unable to reveal");
                        }
                    }
                    Decision::Adopt => {
                        let mut worker = self.candidate.take().unwrap().worker;
                        worker.awaiting_layout = None;
                        self.sh.log(&format!(
                            "native UI: GPUI ready on {adapter:?}, {presents} frames, {} ms",
                            worker.started.elapsed().as_millis()
                        ));
                        self.bridge.handles[1].store(hwnd, Ordering::Release);
                        self.panel = Some(worker);
                        self.retry_exit = false;
                        self.backoff = None;
                        self.fallback = false;
                        self.dirty();
                    }
                }
            }
        }
    }

    fn route(&mut self, scene: State, area: Area, now: Instant) {
        let sampled = self.display.ready(area, now, &self.bridge.tx);
        if let Some(w) = self.panel.as_mut() {
            if !w.update(scene.clone(), &mut self.sequence) {
                let id = w.id;
                self.lost(id);
                return;
            }
            if sampled && (self.output.is_none() || self.output == w.target) {
                self.candidate = None;
                return;
            }
        }
        if !sampled {
            if self.display.stalled()
                && self.panel.is_none()
                && self.candidate.is_none()
                && !self.fallback
            {
                self.sh
                    .log("native UI: display lookup delayed, keeping CPUI");
                self.fallback = true;
                self.dirty();
            }
            return;
        }
        if let Some(c) = self.candidate.as_ref() {
            // Never interleave content updates with the two handshake frames.
            // A changed device or display needs a fresh candidate instead.
            if c.worker.state.rect == scene.rect
                && c.worker.state.prompts.first() == scene.prompts.first()
                && c.worker.state.quick == scene.quick
                && c.worker.state.scale == scene.scale
                && (self.output.is_none() || c.handoff.target == self.output)
            {
                return;
            }
            self.candidate = None;
        }
        if self.backoff.is_some_and(|t| now < t) {
            if self.panel.is_none() && !self.fallback {
                self.fallback = true;
                self.dirty();
            }
            return;
        }
        let mut pending = scene;
        pending.visible = false;
        self.sequence += 1;
        pending.revision = self.sequence;
        let handoff = Handoff::new(self.output, self.sequence);
        self.sh
            .log(&format!("native UI: preparing GPUI on {:?}", self.output));
        match Worker::start(
            &self.base,
            Role::Panel,
            self.sequence,
            self.output,
            pending,
            self.bridge.tx.clone(),
        ) {
            Ok(worker) => self.candidate = Some(Candidate { worker, handoff }),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && !self.retry_exit => {
                self.retry_exit = true;
                self.backoff = Some(now + Duration::from_millis(400));
                self.fallback = self.panel.is_none();
                self.dirty();
            }
            Err(e) => self.unavailable(&format!("start failed ({e})")),
        }
    }

    // Include short exit retries and lookup deadlines in the controller's
    // sleep, even when the resident is already showing the fallback card.
    fn wake_at(&self) -> Instant {
        let mut next = self.next_net.min(self.next_clock).min(self.next_power);
        if self.expanded && self.budget.is_some_and(|b| b.allow_panel) {
            if let Some(at) = self.backoff {
                next = next.min(at);
            }
            if let Some(at) = self.display.deadline() {
                next = next.min(at);
            }
        }
        next
    }

    fn guard(&mut self, now: Instant) {
        if let Some(w) = &mut self.resident {
            if !w.healthy(now, Role::Resident, &mut self.sequence) {
                let id = w.id;
                self.lost(id);
                return;
            }
        }
        if let Some(w) = &mut self.panel {
            if !w.healthy(now, Role::Panel, &mut self.sequence) {
                let id = w.id;
                self.lost(id);
            }
        }
        if self.candidate.as_ref().is_some_and(|c| {
            now.saturating_duration_since(c.worker.started) > Duration::from_secs(5)
        }) {
            self.unavailable("deadline exceeded");
        }
    }

    fn handle(&mut self, msg: Message) {
        match msg {
            Message::Wake => (),
            Message::Open => {
                self.sh.check_quiet();
                self.begin();
            }
            Message::Pressed(x, y) => {
                if self.expanded && !self.over_own_window(x, y) {
                    self.close();
                }
            }
            Message::Output(owner) => {
                if self.display.complete(Instant::now()) {
                    if owner.is_some() && owner != self.output {
                        self.backoff = None;
                    }
                    self.output = owner;
                }
                self.dirty();
            }
            Message::Lost(id) => self.lost(id),
            Message::Response(id, event) => self.respond(id, event),
        }
    }

    pub(super) fn run(mut self, rx: Receiver<Message>) -> Option<String> {
        let _power = power::Subscription::watch();
        self.sh.log("native UI: starting with CPUI, GPUI on demand");
        let mut pending = None;
        let mut settings = None;
        while self.bridge.running.load(Ordering::Acquire) && !self.failed {
            settings = self.bridge.settings.lock().unwrap().take();
            if settings.is_some() {
                break;
            }
            // Taking or returning the Windows strip can wait for Explorer.
            // Process a bounded queue of replies before judging deadlines.
            // A stream of new snapshots must not starve a pong or a close.
            for msg in pending.take().into_iter().chain(rx.try_iter().take(64)) {
                self.handle(msg);
                if self.failed || !self.bridge.running.load(Ordering::Acquire) {
                    break;
                }
            }
            if self.failed || !self.bridge.running.load(Ordering::Acquire) {
                break;
            }
            for key in self.bridge.keys.take_pending() {
                if self.expanded && matches!(key, waku_desktop::hybrid::Command::Focus { .. }) {
                    self.close();
                }
                if let Some(r) = &self.resident {
                    r.send_key(key);
                }
            }
            let now = Instant::now();
            self.guard(now);
            if self.failed {
                break;
            }
            if self.bridge.dirty.swap(false, Ordering::AcqRel) || now >= self.wake_at() {
                self.compose(now);
            }
            if self.failed {
                break;
            }
            if self.bridge.dirty.load(Ordering::Acquire) {
                continue;
            }
            let max = Duration::from_secs(1);
            let wait = self
                .wake_at()
                .saturating_duration_since(Instant::now())
                .min(max);
            match rx.recv_timeout(wait) {
                Ok(message) => pending = Some(message),
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.close();
        island::native_surface(self.sh, None);
        self.bridge.handles[0].store(0, Ordering::Release);
        self.resident = None;
        settings
    }
}
