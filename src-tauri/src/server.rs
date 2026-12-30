// Only this adapter can interact with the desktop pages and the taskbar.
// The listener, HTTP responses and hook clients live in waku-bridge.
use std::sync::Arc;

use agent_core::event::AgentEvent;
use serde_json::{json, Value};
use tauri::{Emitter, Manager};
use waku_bridge::{Host, Ready};
pub use waku_bridge::{listen, serve};
use waku_foundation::Chain;
use waku_runtime::Runtime;

use crate::agents::connection;
use crate::{data, island, pet, taskbar, Shared};

impl Host for Shared {
    fn runtime(&self) -> &Runtime { &self.services.runtime }
    fn activity(&self) -> &connection::Activity { &self.services.activity }
    fn port(&self) -> u16 { self.port }
    fn log(&self, line: &str) { Shared::log(self, line) }
    fn redraw(&self) { Shared::redraw(self) }
    fn apply_event(&self, event: &AgentEvent, chain: Option<Chain>) -> bool { Shared::apply_event(self, event, chain) }
    fn asks_seen(&self) -> bool { Shared::asks_seen(self) }
    fn push_asks(&self) { Shared::push_asks(self) }
    fn alert(&self) {
        let _ = self.app.emit_to("island", "pet:alert", json!({ "mood": "waiting" }));
    }
    fn push_settings(&self) { Shared::push_settings(self) }
    fn put_widget(&self, value: &Value) -> Result<(), &'static str> { Shared::put_widget(self, value) }
    fn come_home(self: &Arc<Self>) { crate::shared::come_home(self); }

    #[cfg(all(windows, feature = "hybrid"))]
    fn native_surface(&self) -> Option<(&'static str, bool)> { crate::hybrid::surface() }

    fn ready(&self) -> Ready {
        Ready { pet: pet::is_ready(self), island: island::is_ready(self), waiting: taskbar::waiting() }
    }

    fn accept_sensors(&self, body: &Value) -> bool {
        let ok = crate::sensors::accept(&self.dir, body);
        if ok && self.settings_open() {
            self.push_settings();
        }
        ok
    }

    fn quit(self: &Arc<Self>, how: data::Quit, why: &str) { Shared::quit(self, how, why) }
    fn debug_windows(&self) -> (Value, Value) { (pet::where_(self), island::where_(self)) }
    fn walk(&self, dx: f64, ms: f64) -> bool { pet::walk(self, dx, ms) }
    fn hold_still(&self, thread: &str, secs: u64) -> bool {
        match thread {
            "taskbar" => taskbar::hold_still(secs),
            "main" => self.app.run_on_main_thread(move || std::thread::sleep(std::time::Duration::from_secs(secs))).is_ok(),
            _ => false,
        }
    }

    // Run code in a page ("pet" or "island") and wait for what it gives back.
    fn evaluate(&self, page: &str, code: &str) -> Option<Value> {
        let win = self.app.get_webview_window(page)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let id = {
            let mut evals = self.evals.lock().unwrap();
            evals.0 += 1;
            let id = evals.0;
            evals.1.insert(id, tx);
            id
        };
        let answer = win.eval(format!("window.__wkEval({id}, () => ({code}))")).ok().and_then(|_| rx.recv_timeout(std::time::Duration::from_secs(3)).ok());
        self.evals.lock().unwrap().1.remove(&id);
        answer
    }
}
