//! Her Codex recording follows the same hooks and session state as the desktop.
//! The demo never starts a listener or answers a real prompt.
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};
use waku_agents::{
    hook::{event_for, read_event},
    state::Hold,
};
use waku_runtime::{SessionCommand, Sessions};

const CODEX: &str = include_str!("../../../test/fixtures/replay/codex.json");
// Show even the shortest-lived states long enough to inspect. The runtime
// always receives the original clock from the recording.
const STEP: Duration = Duration::from_millis(2300);

pub struct Replay {
    sessions: Sessions,
    steps: Vec<Value>,
    pub current: Value,
    pub position: usize,
    due: Option<Instant>,
}

impl Replay {
    pub fn new(now: Instant) -> Self {
        let mut recording: Value = serde_json::from_str(CODEX).expect("bundled recording");
        assert_eq!(recording["agent"], "codex");
        let mut replay = Self {
            sessions: Sessions::default(),
            steps: serde_json::from_value(recording["steps"].take()).expect("recorded steps"),
            current: Value::Null,
            position: 0,
            due: Some(now),
        };
        replay.advance(now);
        replay
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn paused(&self) -> bool {
        self.due.is_none()
    }

    pub fn toggle(&mut self, now: Instant) {
        self.due = self.paused().then_some(now + STEP);
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|at| at <= now) {
            self.advance(now);
            return true;
        }
        false
    }

    pub fn step_once(&mut self, now: Instant) {
        self.due = None;
        self.advance(now);
    }

    fn advance(&mut self, now: Instant) {
        if self.position == self.len() {
            self.position = 0;
            self.sessions = Sessions::default();
        }
        let step = &self.steps[self.position];
        let at = step["at"].as_u64().expect("recorded time");
        if step["do"] == "seen" {
            self.sessions.command(SessionCommand::Seen, at);
        } else if let Some(mut event) = read_event(Some("codex"), step["event"].clone()) {
            // Codex does not access a DSH home.
            let held = step["held"].as_bool().unwrap_or(false);
            if let Some(ev) = event_for(Some("codex"), &mut event, held, at, Path::new("")) {
                self.sessions.apply(&ev, None, at, Hold::Seen);
            }
        }
        self.current = self.sessions.current(at);
        self.position += 1;
        self.due = self.due.map(|_| now + STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_laps_match_the_headless_recording() {
        let expected: Vec<Value> =
            serde_json::from_str(include_str!("../../../test/fixtures/replay/codex.out.json"))
                .unwrap();
        let now = Instant::now();
        let mut demo = Replay::new(now);
        assert_eq!(demo.len(), expected.len());
        for _ in 0..2 {
            for (i, answer) in expected.iter().enumerate() {
                assert_eq!(demo.position, i + 1);
                for field in ["mood", "id", "others", "sessions"] {
                    assert_eq!(
                        demo.current[field],
                        answer["shown"][field],
                        "step {} {field}",
                        i + 1
                    );
                }
                if let Some(row) = answer["sessions"].get(0) {
                    for field in ["name", "project", "step", "detail", "reply"] {
                        assert_eq!(demo.current[field], row[field], "step {} {field}", i + 1);
                    }
                }
                demo.step_once(now);
            }
        }
    }

    #[test]
    fn a_manual_step_pauses_and_resume_allows_a_full_interval() {
        let now = Instant::now();
        let mut demo = Replay::new(now);
        assert!(demo.tick(now + STEP));
        assert_eq!(demo.current["mood"], "working");
        demo.step_once(now + STEP);
        assert!(!demo.tick(now + STEP * 5));
        demo.toggle(now + STEP * 5);
        assert!(!demo.tick(now + STEP * 5));
        assert!(demo.tick(now + STEP * 6));
        assert_eq!(demo.position, 4);
    }
}
