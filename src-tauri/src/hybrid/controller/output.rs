//! Never wait for a graphics driver on her controller thread. There is at
//! most one lookup in flight, even if the user keeps closing and reopening
//! the island while an output is disappearing.
use super::{Area, Duration, Instant, Message};
use std::sync::mpsc::{self, SyncSender};

type Point = (i32, i32);
const TIMEOUT: Duration = Duration::from_millis(750);
const INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default, Debug, Eq, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Waiting {
        until: Option<Instant>,
        stale: bool,
    },
    Ready(Instant),
    Retry(Instant),
}

#[derive(Default)]
pub(super) struct Display {
    phase: Phase,
    requests: Option<SyncSender<Point>>,
}

impl Display {
    pub fn invalidate(&mut self) {
        if let Phase::Waiting { stale, .. } = &mut self.phase {
            *stale = true;
        } else {
            self.phase = Phase::Idle;
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Idle => None,
            Phase::Ready(when) | Phase::Retry(when) => Some(when),
            Phase::Waiting { until, .. } => until,
        }
    }

    pub fn complete(&mut self, now: Instant) -> bool {
        let Phase::Waiting { stale, .. } = self.phase else {
            return false;
        };
        self.phase = if stale {
            Phase::Idle
        } else {
            Phase::Ready(now + INTERVAL)
        };
        !stale
    }

    pub fn stalled(&self) -> bool {
        matches!(
            self.phase,
            Phase::Waiting { until: None, .. } | Phase::Retry(_)
        )
    }

    // A successful lookup with no adapter is normal on Basic Display.
    // Until then, leave a live panel running and do not guess a new GPU.
    pub fn ready(&mut self, area: Area, now: Instant, events: &SyncSender<Message>) -> bool {
        match &mut self.phase {
            Phase::Waiting { until, .. } => {
                if until.is_some_and(|at| now >= at) {
                    *until = None;
                }
                return false;
            }
            Phase::Retry(at) if now < *at => return false,
            Phase::Ready(at) if now < *at => return true,
            _ => (),
        }
        if self.requests.is_none() {
            self.requests = start(events.clone());
        }
        let (x, y, w, h) = area.mon;
        let center = (x.saturating_add(w / 2), y.saturating_add(h / 2));
        if self
            .requests
            .as_ref()
            .is_some_and(|tx| tx.try_send(center).is_ok())
        {
            self.phase = Phase::Waiting {
                until: Some(now + TIMEOUT),
                stale: false,
            };
        } else {
            // A failed thread launch or a disconnected channel is rare.
            // Back off rather than spinning on every content update.
            self.requests = None;
            self.phase = Phase::Retry(now + INTERVAL);
        }
        false
    }
}

fn start(events: SyncSender<Message>) -> Option<SyncSender<Point>> {
    let (tx, rx) = mpsc::sync_channel::<Point>(1);
    std::thread::Builder::new()
        .name("display owner".into())
        .spawn(move || {
            while let Ok((x, y)) = rx.recv() {
                let adapter = crate::gpu::card_of(x, y).map(|(id, _)| id);
                if events.send(Message::Output(adapter)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: Area = Area {
        x: -1920,
        y: 0,
        w: 1920,
        h: 1032,
        sf: 1.0,
        mon: (-1920, 0, 1920, 1080),
    };

    #[test]
    fn an_unresponsive_driver_cannot_accumulate_queries_or_pin_the_wake_timer() {
        let (events, _inbox) = mpsc::sync_channel(1);
        let (tx, requests) = mpsc::sync_channel(1);
        let mut display = Display {
            requests: Some(tx),
            ..Default::default()
        };
        let now = Instant::now();
        assert!(!display.ready(SCREEN, now, &events));
        assert_eq!(requests.try_recv().unwrap(), (-960, 540));
        assert_eq!(display.deadline(), Some(now + TIMEOUT));
        for _ in 0..32 {
            display.invalidate();
            assert!(!display.ready(SCREEN, now + TIMEOUT, &events));
            assert!(display.stalled());
            assert_eq!(display.deadline(), None);
            assert!(requests.try_recv().is_err());
        }
        // When the kernel finally returns, discard the obsolete answer.
        assert!(!display.complete(now + INTERVAL));
        let changed = Area {
            mon: (0, -900, 1600, 900),
            ..SCREEN
        };
        assert!(!display.ready(changed, now + INTERVAL, &events));
        assert_eq!(requests.try_recv().unwrap(), (800, -450));
        assert!(display.complete(now + INTERVAL));
        assert!(display.ready(changed, now + INTERVAL, &events));
    }

    #[test]
    fn a_late_result_is_useful_if_the_screen_has_not_changed() {
        let (events, _inbox) = mpsc::sync_channel(1);
        let (tx, requests) = mpsc::sync_channel(1);
        let mut display = Display {
            requests: Some(tx),
            ..Default::default()
        };
        let now = Instant::now();
        assert!(!display.complete(now));
        assert!(!display.ready(SCREEN, now, &events));
        requests.try_recv().unwrap();
        assert!(!display.ready(SCREEN, now + TIMEOUT, &events));
        assert!(display.stalled());
        let received = now + TIMEOUT + TIMEOUT;
        assert!(display.complete(received));
        assert!(display.ready(SCREEN, received, &events));
        assert!(!display.stalled());
        assert_eq!(display.deadline(), Some(received + INTERVAL));
        assert!(!display.ready(SCREEN, received + INTERVAL, &events));
        assert!(requests.try_recv().is_ok());
    }

    #[test]
    fn a_broken_worker_backs_off_instead_of_guessing_an_adapter() {
        let (events, _inbox) = mpsc::sync_channel(1);
        let (tx, rx) = mpsc::sync_channel(1);
        drop(rx);
        let mut display = Display {
            requests: Some(tx),
            ..Default::default()
        };
        let now = Instant::now();
        assert!(!display.ready(SCREEN, now, &events));
        assert!(display.stalled());
        assert_eq!(display.deadline(), Some(now + INTERVAL));
        assert!(!display.ready(SCREEN, now + TIMEOUT, &events));
        assert!(display.requests.is_none());
    }
}
