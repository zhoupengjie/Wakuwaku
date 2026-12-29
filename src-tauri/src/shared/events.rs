// Agent effects, alerts, widget updates and the greeting.
use super::*;

impl Shared {
    // A reaction of her own, played once over her mood: { react, say }.
    pub fn react(&self, react: &str, say: Value) {
        self.to_pages(PageEvent::React(json!({ "react": react, "say": say })));
    }

    // An agent's event (from its hook, or POST /state) into her sessions,
    // with where its session runs when that was looked up (server.rs); false
    // when it is nothing to a session she shows.
    pub fn apply_event(&self, ev: &agent_core::event::AgentEvent, chain: Option<state::Chain>) -> bool {
        let Some(out) = self.services.runtime.apply(ev, chain, now_ms()) else { return false };
        if out.turns > 0 || out.worked_ms > 0 {
            self.count_today(|t| {
                t.begun(out.turns, waku_platform::calendar::local_hour());
                t.agy_turns += out.turns_without_approvals;
                t.worked_ms += out.worked_ms;
            });
        }
        if out.redraw {
            self.redraw();
        }
        if let Some(react) = out.reaction {
            self.to_pages(PageEvent::React(react));
        }
        for (mood, project) in out.alerts {
            self.alert(&mood, &project);
        }
        true
    }

    // --- Widgets ----------------------------------------------------------------------

    pub fn is_widget_on(&self, id: &str) -> bool { self.services.is_widget_on(id) }
    pub fn is_in_island(&self, id: &str) -> bool { self.services.is_in_island(id) }
    pub fn is_widget_wanted(&self, id: &str) -> bool { self.services.is_widget_wanted(id) }
    pub(crate) fn widgets_said(&self) -> Value { self.services.widgets_said(now_ms()) }
    pub fn widgets_view(&self) -> Value { self.services.widgets_view(now_ms()) }

    // A widget from a script: there it is, and it may open the island for
    // itself. Never one by the id of a third-party plugin's widget that is
    // up now (not any id merely beginning like a plugin's: finding 11), so a
    // plugin cannot claim the person's `cpu_temp` next to a `cpu` plugin.
    pub fn put_widget(&self, v: &Value) -> Result<(), &'static str> {
        self.put_widget_from(v, false)
    }

    // The same from a plugin of hers (plugins.rs), whose buttons are kept
    // (widgets.rs actions).
    pub fn put_plugin_widget(&self, v: &Value) -> Result<(), &'static str> {
        self.put_widget_from(v, true)
    }

    fn put_widget_from(&self, v: &Value, may_act: bool) -> Result<(), &'static str> {
        let put = self.services.put_widget(v, may_act, now_ms())?;
        self.redraw();
        if let Some(words) = put.nudge {
            self.nudge_widget(&put.id, &words);
        }
        Ok(())
    }

    // The island opens for a widget, once: only in sight, when nudges are
    // allowed and the widget is on, and while no session needs you.
    pub fn nudge_widget(&self, id: &str, words: &str) {
        self.nudge_widget_to(id, words, Value::Null);
    }

    // The same, and a click on the island while it says so opens what
    // `open` names ({ tab, … }: a letter on the Mail page) instead of the
    // settings as they were.
    pub fn nudge_widget_to(&self, id: &str, words: &str, open: Value) {
        if self.is_visible() {
            if let Some(event) = self.services.nudge(id, words, open) {
                self.to_pages(event);
            }
        }
    }

    // Today's counts changed: kept, and the widget says so.
    pub fn count_today(&self, change: impl FnOnce(&mut widgets::Today)) {
        if self.services.count_today(&self.dir, &waku_platform::calendar::local_date(), change, now_ms) {
            self.redraw();
        }
    }

    // A chime from her home, and a system notification if asked for.
    fn alert(&self, mood: &str, project: &str) {
        let _ = self.app.emit_to("island", "pet:alert", json!({ "mood": mood }));
        let group = match mood {
            "waiting" => "waiting",
            "error" => "error",
            _ => "done",
        };
        if self.config().notify.get(group).and_then(Value::as_bool) != Some(true) {
            return;
        }
        let lang = self.lang();
        let whose = if project.is_empty() { String::new() } else { i18n::t(lang, "notify.project").replace("{project}", project) };
        let body = i18n::t(lang, &format!("notify.{mood}")).replace("{project}", &whose);
        let sh = shared(&self.app);
        // Off this thread: a toast can take a moment.
        std::thread::spawn(move || {
            if let Err(err) = notify::show(&body) {
                sh.log(&format!("notification failed: {err}"));
            }
        });
    }

    // A hello when she first appears: once, from whichever window is the one up.
    pub fn greet(&self) {
        if self.greeted.swap(true, Ordering::SeqCst) {
            return;
        }
        let is_stale = connection::hooks_status(self.port) == "stale" || connection::codex_hooks_status() == "stale" || connection::opencode_status(self.port) == "stale";
        self.react("wave", json!({ "key": if is_stale { "say.hooksStale" } else { "say.arrived" }, "vars": {} }));
    }
}
