//! One writer at a time, including the timer. All results outlive the lock.
use agent_core::event::AgentEvent;
use serde_json::Value;
use waku_agents::state::{Chain, Hold, Outcome, Pet};
use waku_foundation::lock::Lock;

pub enum SessionCommand {
    Seen,
    Tick,
    CheckStale,
    HideQuiet(u64),
}

/// All parts come from a single lock acquisition. Window-specific fields
/// (sprite, placement and visibility) are added by the desktop adapter.
pub struct Snapshot {
    pub now: Value,
    pub second: Option<String>,
    pub sessions: Value,
}

pub struct Sessions {
    pet: Lock<Pet>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self { pet: Lock::new("pet", Pet::default()) }
    }
}

impl Sessions {
    pub fn apply(&self, ev: &AgentEvent, chain: Option<Chain>, now: u64, hold: Hold) -> Option<Outcome> {
        self.pet.lock().unwrap().apply(ev, chain, now, hold)
    }

    pub fn command(&self, command: SessionCommand, now: u64) -> bool {
        let mut pet = self.pet.lock().unwrap();
        match command {
            SessionCommand::Seen => pet.seen(now),
            SessionCommand::Tick => pet.tick(now),
            SessionCommand::CheckStale => pet.check_stale(now),
            SessionCommand::HideQuiet(ms) => pet.hide_quiet(now, ms),
        }
    }

    pub fn snapshot(&self, now: u64) -> Snapshot {
        let pet = self.pet.lock().unwrap();
        Snapshot { now: pet.get(now), second: pet.second(), sessions: pet.list() }
    }

    // Frequent reads of the current session do not build the whole list.
    pub fn current(&self, now: u64) -> Value {
        self.pet.lock().unwrap().get(now)
    }

    pub fn mood(&self, now: u64) -> String {
        self.pet.lock().unwrap().mood(now)
    }

    pub fn wants_you(&self) -> bool {
        self.pet.lock().unwrap().wants_you()
    }

    pub fn names(&self) -> Vec<String> {
        self.pet.lock().unwrap().names()
    }

    pub fn has_chain(&self, session: &str) -> bool {
        self.pet.lock().unwrap().has_chain(session)
    }

    pub fn jump_target(&self, session: &str) -> Option<(Chain, Vec<String>)> {
        self.pet.lock().unwrap().jump_target(session)
    }

    pub fn jump_targets(&self) -> Vec<(String, String, Chain, Vec<String>)> {
        let pet = self.pet.lock().unwrap();
        let list = pet.list();
        list.as_array()
            .map(|all| {
                all.iter()
                    .filter(|s| s["jump"] == true)
                    .filter_map(|s| {
                        let id = s["id"].as_str()?.to_string();
                        let (chain, hints) = pet.jump_target(&id)?;
                        Some((id, s["mood"].as_str().unwrap_or("idle").to_string(), chain, hints))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}
