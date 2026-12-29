//! The same hook normalization for the live server and recorded sessions.
use std::path::Path;

use agent_core::event::{Agent, AgentEvent};
use serde_json::{json, Value};

use crate::events;

// An agent's event as she takes it: OpenCode's by the names Claude Code's
// hooks have (the prompts and the jump read them so), every agent's but
// Claude Code's tagged with its name for the prompts (asks.rs). None for one
// that is nothing to her.
pub fn read_event(agent: Option<&str>, mut event: Value) -> Option<Value> {
    if agent == Some("opencode") {
        event = agent_core::opencode::normalize(&event);
        if event.is_null() {
            return None;
        }
    }
    if agent == Some("agy") {
        events::agy::with_seen(&mut event);
    }
    if let (Some(agent), Some(fields)) = (agent, event.as_object_mut()) {
        fields.insert("agent".into(), json!(agent));
    }
    Some(event)
}

// What an event she took (read_event) says a session is doing, each agent's
// read its own way (agent-core) at `now`: Antigravity's given the person's
// words and its reply from its transcript first (its PermissionRequest in
// Claude Code's words, from events::agy::for_ask); a DSH prompt she does not
// hold (`held`) to be approved in DSH. Her sessions are kept from it
// (state.rs), and the apps listening are sent it (agent-hub).
// Also the replay tests' way in (replay.rs).
pub fn event_for(agent: Option<&str>, event: &mut Value, held: bool, now: u64, dsh_home: &Path) -> Option<AgentEvent> {
    if agent == Some("agy") && event["hook_event_name"] == "PermissionRequest" {
        return agent_core::claude::to_event(event, Agent::Agy);
    }
    let mut ev = agent_core::read(Agent::from_tag(agent), event, &agent_core::Context { now, dsh_home })?;
    if agent == Some("dsh") && event["hook_event_name"] == "PermissionRequest" && !held {
        agent_core::dsh::answered_in_dsh(&mut ev);
    }
    Some(ev)
}
