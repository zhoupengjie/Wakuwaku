//! Bounded latest-value delivery. A window title or network rate change
//! supersedes an older scene. Layout transitions and pings are ordered.
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
};
use waku_desktop::hybrid::Command;

#[derive(Default)]
struct Queue {
    pending: VecDeque<Command>,
    stopped: bool,
}

impl Queue {
    // Keep a single FIFO so a delayed focus cannot overtake a hide. Auto-repeat
    // may displace old navigation steps, never the release of her keyboard.
    fn trim_keys(&mut self, limit: usize, same: fn(&Command) -> bool) {
        let oldest = self
            .pending
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, cmd)| same(cmd).then_some(i))
            .nth(limit - 1);
        if let Some(i) = oldest {
            self.pending.remove(i);
        }
    }

    fn room_for(&mut self, cmd: &Command) -> bool {
        match cmd {
            Command::Focus { .. } => self.trim_keys(6, |c| matches!(c, Command::Focus { .. })),
            // Keep the last pause/release pair, even during a burst of Win+T.
            Command::Keyboard(_) => self.trim_keys(2, |c| matches!(c, Command::Keyboard(_))),
            // Preserve the original eight slots for her layout and heartbeats.
            Command::Update(_) | Command::Ping(_) => {
                return self
                    .pending
                    .iter()
                    .filter(|c| matches!(c, Command::Update(_) | Command::Ping(_)))
                    .count()
                    < 8;
            }
            Command::Quit => (),
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Outbox {
    state: Mutex<Queue>,
    ready: Condvar,
}

impl Outbox {
    pub fn send(&self, cmd: Command) -> bool {
        let mut q = self.state.lock().unwrap();
        if q.stopped {
            return false;
        }
        if matches!(cmd, Command::Quit) {
            q.pending.clear();
            q.stopped = true;
        } else if let (Some(Command::Update(previous)), Command::Update(next)) =
            (q.pending.back(), &cmd)
        {
            if previous.rect == next.rect
                && previous.scale == next.scale
                && previous.visible == next.visible
                && previous.taskbar == next.taskbar
            {
                q.pending.pop_back();
            }
        }
        if !q.room_for(&cmd) {
            return false;
        }
        q.pending.push_back(cmd);
        drop(q);
        self.ready.notify_one();
        true
    }

    // The bridge wakes her controller separately. Process the whole keyboard
    // burst without holding this lock while talking to the resident.
    pub fn take_pending(&self) -> VecDeque<Command> {
        std::mem::take(&mut self.state.lock().unwrap().pending)
    }

    pub fn receive(&self) -> Command {
        let mut q = self.state.lock().unwrap();
        loop {
            if let Some(cmd) = q.pending.pop_front() {
                return cmd;
            }
            if q.stopped {
                return Command::Quit;
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    pub fn stop(&self) {
        let mut q = self.state.lock().unwrap();
        q.stopped = true;
        q.pending.clear();
        self.ready.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waku_desktop::hybrid::State;

    #[test]
    fn held_win_t_cannot_displace_focus_release_layout_or_ping() {
        let q = Outbox::default();
        let step = Command::Focus {
            tray: false,
            back: false,
        };
        for _ in 0..100 {
            assert!(q.send(step.clone()));
        }
        assert!(q.send(Command::Keyboard(true)));
        let hide = Command::Update(Box::new(State {
            revision: 8,
            visible: false,
            ..Default::default()
        }));
        assert!(q.send(hide.clone()));
        assert!(q.send(Command::Ping(42)));
        for _ in 0..100 {
            assert!(q.send(step.clone()));
        }
        let tray = Command::Focus {
            tray: true,
            back: true,
        };
        assert!(q.send(tray.clone()));
        assert!(q.send(Command::Keyboard(false)));
        let pending = q.take_pending();
        assert_eq!(pending.len(), 10);
        assert_eq!(pending[0], Command::Keyboard(true));
        assert_eq!(pending[1], hide);
        assert_eq!(pending[2], Command::Ping(42));
        assert_eq!(pending[8], tray);
        assert_eq!(pending[9], Command::Keyboard(false));
        assert!(q.take_pending().is_empty());
        assert!(q.send(Command::Keyboard(true)));
        assert_eq!(q.receive(), Command::Keyboard(true));
    }

    #[test]
    fn a_full_render_queue_still_takes_the_last_keyboard_cycle() {
        let q = Outbox::default();
        for i in 0..8 {
            assert!(q.send(Command::Ping(i)));
        }
        assert!(!q.send(Command::Ping(8)));
        for _ in 0..100 {
            assert!(q.send(Command::Keyboard(false)));
            assert!(q.send(Command::Focus {
                tray: true,
                back: false
            }));
            assert!(q.send(Command::Keyboard(true)));
        }
        {
            let pending = &q.state.lock().unwrap().pending;
            assert_eq!(pending.len(), 16);
            for (i, cmd) in pending.iter().take(8).enumerate() {
                assert_eq!(*cmd, Command::Ping(i as u64));
            }
            assert_eq!(pending[13], Command::Keyboard(false));
            assert!(matches!(pending[14], Command::Focus { tray: true, .. }));
            assert_eq!(pending[15], Command::Keyboard(true));
        }
        assert!(q.send(Command::Quit));
        assert_eq!(q.receive(), Command::Quit);
        assert!(!q.send(Command::Keyboard(true)));
    }

    #[test]
    fn a_burst_keeps_only_latest_content_but_never_loses_a_visibility_change() {
        let q = Outbox::default();
        for i in 1..=100 {
            assert!(q.send(Command::Update(Box::new(State {
                revision: i,
                visible: true,
                ..Default::default()
            }))));
        }
        assert!(q.send(Command::Update(Box::new(State {
            revision: 101,
            visible: false,
            ..Default::default()
        }))));
        assert!(q.send(Command::Ping(15)));
        assert!(q.send(Command::Update(Box::new(State {
            revision: 102,
            visible: true,
            ..Default::default()
        }))));
        assert!(matches!(
            q.receive(),
            Command::Update(s) if s.revision == 100
        ));
        assert!(matches!(
            q.receive(),
            Command::Update(s) if s.revision == 101
        ));
        assert_eq!(q.receive(), Command::Ping(15));
        assert!(q.send(Command::Quit));
        assert_eq!(q.receive(), Command::Quit);
        assert!(!q.send(Command::Ping(16)));
    }
}
