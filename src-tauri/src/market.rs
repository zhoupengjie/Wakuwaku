use serde_json::{json, Value};
use tauri::AppHandle;
use waku_addons::market::command;
pub use waku_addons::market::{start, updates_view};

use crate::shared;

// --- The settings' command ------------------------------------------------------------
// One command for all of it (each costs the exe some KB of glue): index
// (arg "force": read again), install (arg: its id; answered once it is in,
// or why not, its steps told meanwhile), updateAll, cancel (arg: its id).
#[tauri::command]
pub async fn market(app: AppHandle, what: String, arg: Option<String>) -> Value {
    let sh = shared(&app);
    let arg = arg.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || command(sh.as_ref(), &what, &arg))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": { "code": "what", "detail": e.to_string() } }))
}
