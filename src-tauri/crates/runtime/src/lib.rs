//! State owned by one running instance. No window handles or global instance.
mod events;
pub mod prompts;
pub mod sessions;

use std::path::Path;
use std::sync::Arc;

use agent_core::event::{Agent, AgentEvent};
use serde_json::{Map, Value};
use waku_agents::state::{Chain, Hold, IDLE_HIDE_MIN};
use waku_foundation::lock::Lock;
use waku_settings::{config::Config, data};

pub use events::PageEvent;
pub use prompts::{Prompts, Responder};
pub use sessions::{SessionCommand, Sessions, Snapshot};

pub struct Runtime {
    settings: Lock<Arc<Config>>,
    pub sessions: Sessions,
    pub prompts: Prompts,
    pub hub: agent_hub::Hub,
}

/// Effects to deliver after applying a session event and releasing its lock.
pub struct Effects {
    pub redraw: bool,
    pub reaction: Option<Value>,
    pub alerts: Vec<(String, String)>,
    pub turns: u64,
    pub turns_without_approvals: u64,
    pub worked_ms: u64,
}

impl Runtime {
    pub fn new(settings: Map<String, Value>, hub: agent_hub::Hub) -> Self {
        Self {
            settings: Lock::new("settings", Arc::new(Config::from_map(settings))),
            sessions: Sessions::default(),
            prompts: Prompts::default(),
            hub,
        }
    }

    /// A reader can keep several values from the same revision without holding a lock.
    pub fn config(&self) -> Arc<Config> {
        self.settings.lock().unwrap().clone()
    }

    /// Serialize read-modify-write so independent changes cannot overwrite one another.
    pub fn keep_settings(&self, dir: &Path, change: impl FnOnce(&mut Map<String, Value>)) {
        let mut now = self.settings.lock().unwrap();
        let mut map = now.map().clone();
        change(&mut map);
        data::save(dir, &map);
        *now = Arc::new(Config::from_map(map));
    }

    pub fn apply(&self, ev: &AgentEvent, chain: Option<Chain>, now: u64) -> Option<Effects> {
        let config = self.config();
        let hold = config.hold.map_or(Hold::Seen, Hold::Secs);
        let out = self.sessions.apply(ev, chain, now, hold)?;
        // Reasonix and the DSH bridge have no approvals here. A DSH plugin
        // approval on the panel still counts when the person gives it.
        let without = matches!(ev.agent, Agent::Dsh | Agent::Reasonix);
        Some(Effects {
            redraw: out.changed,
            reaction: out.react,
            alerts: if config.dnd { Vec::new() } else { out.alerts },
            turns: out.turns,
            turns_without_approvals: if without { out.turns } else { 0 },
            worked_ms: out.worked_ms,
        })
    }

    /// On the minute, check for stale sessions in both the pet and the local hub.
    pub fn tick(&self, now: u64, check_stale: bool) -> bool {
        static TEST: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        let override_ms = TEST.get_or_init(|| std::env::var("WAKUWAKU_IDLE_HIDE_MS").ok().and_then(|s| s.parse().ok()));
        let hide = override_ms.unwrap_or_else(|| self.config().idle_hide_min.unwrap_or(IDLE_HIDE_MIN) * 60_000);
        let mut changed = self.sessions.command(SessionCommand::Tick, now);
        if check_stale {
            changed |= self.sessions.command(SessionCommand::CheckStale, now);
            self.hub.tick(now);
        }
        changed | self.sessions.command(SessionCommand::HideQuiet(hide), now)
    }
}

#[cfg(test)]
mod tests;
