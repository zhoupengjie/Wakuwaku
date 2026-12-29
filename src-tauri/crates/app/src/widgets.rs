use std::path::Path;

use serde_json::{json, Value};
use waku_runtime::PageEvent;
use waku_settings::config::Config;
use waku_widgets::{Put, Today};

use crate::{plugins, preferences as settings, Services};

fn is_on(config: &Config, id: &str) -> bool {
    !config.widgets_off.iter().any(|o| o == id)
}

impl Services {
    pub fn is_widget_on(&self, id: &str) -> bool {
        is_on(&self.runtime.config(), id)
    }

    // In the closed island: on, and not put on the desktop, nor on the
    // taskbar while that is her home (a widget in one place, settings.rs
    // is_placed_out).
    pub fn is_in_island(&self, id: &str) -> bool {
        let config = self.runtime.config();
        is_on(&config, id) && !settings::is_placed_out(&config.desk_layout, &config.taskbar_layout, config.home() == "taskbar", id)
    }

    // On in the island, put on the taskbar (taskbarLayout) while she is the
    // taskbar, or on the desktop (deskLayout): a built-in one is worked out then.
    pub fn is_widget_wanted(&self, id: &str) -> bool {
        let config = self.runtime.config();
        is_on(&config, id) || (config.home() == "taskbar" && settings::is_on_taskbar(&config.taskbar_layout, id)) || (cfg!(windows) && settings::is_on_desk(&config.desk_layout, id))
    }

    // The widgets with something to say, each saying whether it is on.
    pub fn widgets_said(&self, now: u64) -> Value {
        Value::Array(self.widgets_view(now).as_array().into_iter().flatten().filter(|w| !w["value"].is_null()).cloned().collect())
    }

    // Every widget, in the person's order, on or off.
    pub fn widgets_view(&self, now: u64) -> Value {
        let config = self.runtime.config();
        self.widgets.lock().unwrap().view(now, &config.widgets_off, &config.widget_order, &|id: &str| plugins::owner_of(id))
    }

    // Check ownership and publish under the same lock. Her caller gets
    // the redraw and optional nudge only once that lock has been released.
    pub fn put_widget(&self, v: &Value, may_act: bool, now: u64) -> Result<Put, &'static str> {
        let mut widgets = self.widgets.lock().unwrap();
        if v.get("id").and_then(Value::as_str).is_some_and(|id| widgets.is_addon(id)) {
            return Err("id: taken by a plugin");
        }
        widgets.put_from(v, now, may_act)
    }

    pub fn nudge(&self, id: &str, words: &str, open: Value) -> Option<PageEvent> {
        let config = self.runtime.config();
        if !config.widget_nudge || !is_on(&config, id) || self.runtime.sessions.wants_you() {
            return None;
        }
        let (label, value, private) = self.widgets.lock().unwrap().label_of(id)?;
        Some(PageEvent::Nudge(json!({ "id": id, "words": words, "label": label, "value": value, "private": private, "open": open })))
    }

    pub fn count_today(&self, dir: &Path, date: &str, change: impl FnOnce(&mut Today), now: impl FnOnce() -> u64) -> bool {
        let (words, detail) = {
            let mut today = self.today.lock().unwrap();
            today.roll(date);
            change(&mut today);
            today.save(dir);
            (today.words(), today.detail())
        };
        self.widgets.lock().unwrap().set_built_in_with("today", words, detail, now())
    }
}
