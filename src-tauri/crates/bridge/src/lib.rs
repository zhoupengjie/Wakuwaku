//! Her local HTTP listener and the hook clients that post to it.
//! She can serve an application without owning its UI or event loop.
use std::sync::Arc;

use agent_core::event::AgentEvent;
use serde_json::Value;
use waku_agents::events;
use waku_connections::connection;
use waku_foundation::{lock, now_ms, spawn_named, Chain};
use waku_maintenance::{crash, starts, updates};
use waku_platform::{detach, jump, notify};
use waku_runtime::Runtime;
use waku_settings::data;

pub mod hooks;
mod app_asks;
mod server;

pub use server::serve;
pub use tiny_http::Server as Listener;

pub fn listen(port: u16) -> Result<Listener, Box<dyn std::error::Error + Send + Sync>> {
    tiny_http::Server::http(("127.0.0.1", port))
}

/// The desktop reports page readiness separately from the listening port.
pub struct Ready {
    pub pet: bool,
    pub island: bool,
    pub waiting: bool,
}

pub trait Host: Send + Sync + 'static {
    fn runtime(&self) -> &Runtime;
    fn native_surface(&self) -> Option<(&'static str, bool)> { None }
    fn activity(&self) -> &connection::Activity;
    fn port(&self) -> u16;
    fn log(&self, line: &str);
    fn redraw(&self);
    fn apply_event(&self, event: &AgentEvent, chain: Option<Chain>) -> bool;
    fn asks_seen(&self) -> bool;
    fn push_asks(&self);
    fn alert(&self);
    fn push_settings(&self);
    fn put_widget(&self, value: &Value) -> Result<(), &'static str>;
    fn come_home(self: &Arc<Self>);
    fn ready(&self) -> Ready;
    fn accept_sensors(&self, body: &Value) -> bool;
    fn quit(self: &Arc<Self>, how: data::Quit, why: &str);
    fn debug_windows(&self) -> (Value, Value);
    fn evaluate(&self, page: &str, code: &str) -> Option<Value>;
    fn walk(&self, dx: f64, ms: f64) -> bool;
    fn hold_still(&self, thread: &str, secs: u64) -> bool;
}
