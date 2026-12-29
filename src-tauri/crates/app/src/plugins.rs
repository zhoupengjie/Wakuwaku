//! One catalog for the settings and all the places a widget can appear.
use serde_json::Value;
use waku_addons as addons;
use waku_plugins::built_in_owner;
pub use waku_plugins::PLUGINS;

pub fn owner_of(widget: &str) -> Option<String> {
    built_in_owner(widget).map(str::to_string).or_else(|| addons::owner_of(widget))
}

pub fn is_ok(v: &Value) -> bool {
    waku_plugins::is_ok_with(v, addons::is_conf_ok)
}

pub fn clean(v: &Value) -> Value {
    waku_plugins::clean_with(v, addons::clean_conf)
}
