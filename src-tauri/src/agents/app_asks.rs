// Bridge POST /ask decisions to the desktop prompt panel.
use serde_json::{json, Value};
use tauri::Emitter;

use crate::lock::Lock;
use crate::{now_ms, Shared};
pub use waku_agents::app_asks::Reply;
use waku_agents::app_asks::{asked_of, next_id, undecided, Added, Store, MOST_WAITING};

static STORE: Lock<Store<Reply>> = Lock::new("app_asks::STORE", Store::new());

fn store() -> crate::lock::Guard<'static, Store<Reply>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

// --- For her ---------------------------------------------------------------------------------

// A POST /ask read (server.rs): checked, then held for the person, or
// answered at once (wrong, taken back, off, nobody here, decided before,
// too many). The store's lock is let go before her prompts are pushed,
// which read it.
pub fn take(sh: &Shared, body: &Value, reply: Reply) {
    let asked = match asked_of(body) {
        Ok(asked) => asked,
        Err(why) => return reply(400, json!({ "error": why })),
    };
    if asked.cancel {
        let taken = store().cancel(&asked.key);
        if taken {
            sh.log("app ask taken back by the program");
            sh.push_asks();
        }
        return reply(200, json!({ "ok": taken }));
    }
    if !sh.config().app_asks {
        return reply(200, undecided(&asked.key, "off"));
    }
    // Out of sight nobody can answer: the program asks its own way, as an
    // agent's prompt goes back to its terminal.
    if !sh.asks_seen() {
        return reply(200, undecided(&asked.key, "away"));
    }
    let id = next_id();
    let app = asked.app.clone();
    let added = store().add(id, asked, reply, now_ms());
    match added {
        Added::Waits => {
            sh.log(&format!("app ask {id} from {app}: waits on the person"));
            sh.push_asks();
            // Her chime for something waiting, the island up, as for an agent's.
            let _ = sh.app.emit_to("island", "pet:alert", json!({ "mood": "waiting" }));
        }
        Added::Again => sh.log(&format!("app ask from {app}: decided before, told again")),
        Added::Full => sh.log(&format!("app ask from {app}: turned away, {MOST_WAITING} waiting")),
    }
}

pub fn answer(id: u64, action: &str) -> bool {
    store().answer(id, action, now_ms())
}

pub fn dismiss(id: u64) -> bool {
    store().dismiss(id)
}

pub fn expire(now: u64) -> usize {
    store().expire(now)
}

pub fn clear(reason: &str) -> usize {
    store().clear(reason)
}

pub fn holds(id: u64) -> bool {
    store().holds(id)
}

pub fn is_empty() -> bool {
    store().is_empty()
}

pub fn views() -> Vec<Value> {
    store().views()
}
