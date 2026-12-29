//! What account sync and letter processing need from the application.
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use waku_settings::config::Config;

use crate::Service;

pub trait Host: Send + Sync + Sized + 'static {
    fn mail(&self) -> &Service;
    fn dir(&self) -> &Path;
    fn port(&self) -> u16;
    fn config(&self) -> Arc<Config>;
    fn lang(&self) -> &'static str;
    fn change(self: &Arc<Self>, patch: Value);
    fn snapshot(&self) -> Value;
    fn settings_open(&self) -> bool;
    fn push_settings(&self);
    fn settings_changed(&self) -> Box<dyn FnOnce() + Send>;
    fn log(&self, line: &str);
    fn redraw(&self);
    fn prompt_waiting(&self);
    fn push_asks(&self);
    fn is_visible(&self) -> bool;
    fn remove_widgets(&self, ids: &[String]) -> bool;
    fn put_inbox(&self, id: &str, color: &str, label: Value, value: Value, detail: Value) -> bool;
    fn nudge_widget(&self, id: &str, words: &str);
    fn nudge_widget_to(&self, id: &str, words: &str, open: Value);
}
