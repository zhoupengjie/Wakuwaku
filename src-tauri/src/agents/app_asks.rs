// The effects of POST /ask on her desktop. The runtime owns both queues.
use serde_json::{json, Value};
use tauri::Emitter;
use waku_agents::app_asks::{Reply, MOST_WAITING};
use waku_runtime::prompts::AppRequest;

use crate::{now_ms, Shared};

pub fn take(sh: &Shared, body: &Value, reply: Reply) {
    let enabled = sh.config().app_asks;
    match sh.services.runtime.prompts.take_app(body, reply, enabled, || sh.asks_seen(), now_ms()) {
        AppRequest::Replied => (),
        AppRequest::Cancelled => {
            sh.log("app ask taken back by the program");
            sh.push_asks();
        }
        AppRequest::Waiting { id, app } => {
            sh.log(&format!("app ask {id} from {app}: waits on the person"));
            sh.push_asks();
            let _ = sh.app.emit_to("island", "pet:alert", json!({ "mood": "waiting" }));
        }
        AppRequest::Repeated(app) => sh.log(&format!("app ask from {app}: decided before, told again")),
        AppRequest::Full(app) => sh.log(&format!("app ask from {app}: turned away, {MOST_WAITING} waiting")),
    }
}
