// Third-party plugins (addons/mod.rs). From the island's page: what a plugin asks of her.
use super::*;

// --- From the island's page --------------------------------------------------------------
// Four commands for all of it (each command costs the exe some KB of glue):
// which to run, what a running plugin asks (in its name, as the page knows
// it by its frame) and what the watchdog does to one, what the settings do
// with packages; and from any page holding a card drawn by a view, that
// view's data and its messages (addon_view).

// Which to run, now (the page as it starts; addons:changed as it changes).
#[tauri::command]
pub async fn addons_running(app: AppHandle) -> Value {
    let sh = shared(&app);
    running(sh.as_ref())
}

// A running plugin's asking (src/pet/addons.ts), from the island's page
// alone: widget { sub, data }, remove { sub }, fetch { url, method, headers,
// body }, storage { op, key, value }, notify { text }, hardware, said {
// line }. And its watchdog's: stop { why, since, times } (one not answering
// or too busy, stopped until turned on again), views { on } (every view
// taken away while it starts the plugins' frames anew, and back; id "").
// Its answer, or { error }.
#[tauri::command]
pub async fn addon_call(app: AppHandle, window: WebviewWindow, id: String, what: String, args: Value) -> Value {
    if window.label() != "island" {
        return json!({ "error": "the island's page only" });
    }
    let sh = shared(&app);
    tauri::async_runtime::spawn_blocking(move || call(sh.as_ref(), &id, &what, &args)).await.unwrap_or_else(|e| json!({ "error": e.to_string() }))
}

// A card's view (src/pet/views.ts), from her island's page or a desktop's:
// data, the page to show for a widget drawn by its plugin's view and what
// to hand it ({ page, data, rev }); send { message }, a message of the view
// for its plugin's main.js, told the island's page (addons:view { id, sub,
// message }), as the page holding the view knows it by its frame. Ten a
// second for each plugin at most, 64 KB each. { error } when not.
#[tauri::command]
pub async fn addon_view(app: AppHandle, window: WebviewWindow, what: String, widget: String, message: Option<Value>) -> Value {
    if !may_view(window.label()) {
        return json!({ "error": "her pages only" });
    }
    let sh = shared(&app);
    view_call(sh.as_ref(), &what, &widget, message).unwrap_or_else(|e| json!({ "error": e }))
}

// The settings' doings with packages: inspect (a .zip looked at for the
// page's confirm, nothing written; a pack whose pet or folder is someone
// else's, refused already), install (after it), uninstall (a plugin taken
// away, with its settings, storage and places), uninstallPack (a pack,
// arg "<kind>:<id>": packs.rs uninstall), pick (a .zip picked in Windows'
// own dialog over her island: { path }, null when closed), revive (one
// stopped turned on again). `arg`: the path, or the id.
#[tauri::command]
pub async fn addon_manage(app: AppHandle, what: String, arg: Option<String>, sha: Option<String>) -> Value {
    let sh = shared(&app);
    tauri::async_runtime::spawn_blocking(move || manage(sh.as_ref(), &what, arg.as_deref().unwrap_or(""), sha.as_deref())).await.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}
