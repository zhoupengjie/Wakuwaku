// Tauri adapter for mail. Account credentials, message parsing, delivery
// and synchronization live in waku-mail.
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
pub use waku_mail::{agent, codes, kick_all, proxy, stop_all, sync, Service};

use crate::{config, now_ms, settings, shared, Shared};

impl waku_mail::Host for Shared {
    fn mail(&self) -> &Service { &self.services.mail }
    fn dir(&self) -> &Path { &self.dir }
    fn port(&self) -> u16 { self.port }
    fn config(&self) -> Arc<config::Config> { Shared::config(self) }
    fn lang(&self) -> &'static str { Shared::lang(self) }
    fn change(self: &Arc<Self>, patch: Value) { Shared::change(self, patch) }
    fn snapshot(&self) -> Value { settings::snapshot(self) }
    fn settings_open(&self) -> bool { Shared::settings_open(self) }
    fn push_settings(&self) { Shared::push_settings(self) }
    fn settings_changed(&self) -> Box<dyn FnOnce() + Send> {
        let app = self.app.clone();
        Box::new(move || shared(&app).push_settings())
    }
    fn log(&self, line: &str) { Shared::log(self, line) }
    fn redraw(&self) { Shared::redraw(self) }
    fn prompt_waiting(&self) {
        let _ = self.app.emit_to("island", "pet:alert", json!({ "mood": "waiting" }));
    }
    fn push_asks(&self) { Shared::push_asks(self) }
    fn is_visible(&self) -> bool { Shared::is_visible(self) }
    fn remove_widgets(&self, ids: &[String]) -> bool {
        let mut widgets = self.services.widgets.lock().unwrap();
        ids.iter().fold(false, |changed, id| widgets.remove(id) | changed)
    }
    fn put_inbox(&self, id: &str, color: &str, label: Value, value: Value, detail: Value) -> bool {
        self.services.widgets.lock().unwrap().put_owned(id, "mail", color, label, value, detail, true, now_ms())
    }
    fn nudge_widget(&self, id: &str, words: &str) { Shared::nudge_widget(self, id, words) }
    fn nudge_widget_to(&self, id: &str, words: &str, open: Value) { Shared::nudge_widget_to(self, id, words, open) }
}

#[tauri::command]
pub async fn mail_hand(app: AppHandle, id: String, uid: u32, agent: String, how: String, folder: Option<String>) -> Value {
    waku_mail::agent::mail_hand(shared(&app), id, uid, agent, how, folder).await
}

#[tauri::command]
pub async fn mail_say(app: AppHandle, key: String, text: String) -> Value {
    waku_mail::agent::mail_say(shared(&app), key, text).await
}

#[tauri::command]
pub async fn mail_letters(app: AppHandle, id: String, count: u32, filter: String) -> Value {
    waku_mail::letters::mail_letters(shared(&app), id, count, filter).await
}

#[tauri::command]
pub async fn mail_flag(app: AppHandle, id: String, uid: u32, on: bool, folder: Option<String>) -> Value {
    waku_mail::letters::mail_flag(shared(&app), id, uid, on, folder).await
}

#[tauri::command]
pub async fn mail_letter(app: AppHandle, id: String, uid: u32, folder: Option<String>) -> Value {
    waku_mail::letters::mail_letter(shared(&app), id, uid, folder).await
}

#[tauri::command]
pub async fn mail_open_link(app: AppHandle, url: String) -> bool {
    waku_mail::letters::mail_open_link(shared(&app), url).await
}

#[tauri::command]
pub fn mail_kick(app: AppHandle, id: String) {
    waku_mail::mail_kick(shared(&app), id)
}

#[tauri::command]
pub fn mail_draft(app: AppHandle) -> Value {
    waku_mail::mail_draft(shared(&app))
}

#[tauri::command]
pub fn mail_keep_draft(app: AppHandle, draft: Value) {
    waku_mail::mail_keep_draft(shared(&app), draft)
}

#[tauri::command]
pub async fn mail_discover(app: AppHandle, address: String, proxy: Option<Value>) -> Value {
    waku_mail::mail_discover(shared(&app), address, proxy).await
}

#[tauri::command]
pub async fn mail_probe(app: AppHandle, host: Value, port: Value, security: String, kind: Option<String>, proxy: Option<Value>) -> Value {
    waku_mail::mail_probe(shared(&app), host, port, security, kind, proxy).await
}

#[tauri::command]
pub async fn mail_save(app: AppHandle, account: Value, password: String) -> Value {
    waku_mail::mail_save(shared(&app), account, password).await
}

#[tauri::command]
pub async fn mail_remove(app: AppHandle, id: String) -> Value {
    waku_mail::mail_remove(shared(&app), id).await
}

#[tauri::command]
pub async fn mail_switch(app: AppHandle, id: String, on: bool) -> Value {
    waku_mail::mail_switch(shared(&app), id, on).await
}

#[tauri::command]
pub async fn mail_send(app: AppHandle, letter: Value) -> Value {
    waku_mail::send::mail_send(shared(&app), letter).await
}

// Account, model and synchronization details are only queried in mail builds.
pub fn with_snapshot(sh: &Shared, mut snapshot: Value) -> Value {
    snapshot["mail"] = waku_mail::view(sh);
    snapshot["mailAgents"] = agent::available();
    snapshot["mailModels"] = agent::models(sh);
    snapshot["mailTalks"] = Value::Object(agent::talks(sh));
    snapshot["mailSystemProxy"] = proxy::system_view();
    snapshot["mailRev"] = json!(waku_mail::rev());
    snapshot
}
