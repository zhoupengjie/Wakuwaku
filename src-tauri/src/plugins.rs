// Connect the built-in jobs and the separately sandboxed installed plugins.
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use waku_plugins::built_in_owner;
pub use waku_plugins::{act, sync, view, wake, Service, PLUGINS};

use crate::{addons, shared, Shared};

impl waku_plugins::Host for Shared {
    fn plugins(&self) -> &Service { &self.plugins }
    fn host(&self) -> Arc<Self> { shared(&self.app) }
    fn dir(&self) -> &Path { &self.dir }
    fn plugin_settings(&self) -> Value { self.config().plugins.clone() }
    fn lang(&self) -> &'static str { Shared::lang(self) }
    fn is_quiet(&self) -> bool { Shared::is_quiet(self) }
    fn is_visible(&self) -> bool { Shared::is_visible(self) }
    fn put_plugin_widget(&self, widget: &Value) -> Result<(), &'static str> { Shared::put_plugin_widget(self, widget) }
    fn remove_stale(&self, ids: &[&str]) -> bool {
        self.widgets.lock().unwrap().remove_scripted(|id| built_in_owner(id).is_some_and(|o| ids.contains(&o)))
    }
    fn sync_installed(&self) -> bool { addons::sync(self) }
    fn log(&self, line: &str) { Shared::log(self, line) }
}

pub fn owner_of(widget: &str) -> Option<String> {
    built_in_owner(widget).map(str::to_string).or_else(|| addons::owner_of(widget))
}

pub fn is_ok(v: &Value) -> bool {
    waku_plugins::is_ok_with(v, addons::is_conf_ok)
}

pub fn clean(v: &Value) -> Value {
    waku_plugins::clean_with(v, addons::clean_conf)
}
