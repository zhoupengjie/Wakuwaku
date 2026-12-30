//! Validate live surface identities, shell item keys and fresh prompts before acting.
use super::*;

impl Controller<'_> {
    pub(super) fn input(&mut self, id: u64, action: Action) {
        // A click on the close button during the opening motion cancels
        // the handoff. No other staged input can mutate application state.
        if action == Action::Close
            && self.candidate.as_ref().is_some_and(|c| {
                c.worker.id == id && c.handoff.stage == waku_desktop::hybrid::Stage::Revealing
            })
        {
            self.close();
            return;
        }
        let resident = self
            .resident
            .as_ref()
            .filter(|w| w.id == id && w.state.visible && w.hwnd != 0);
        let from_panel = self.panel.as_ref().is_some_and(|w| w.id == id);
        if (!from_panel && resident.is_none()) || !island::is_shown(self.sh) {
            return;
        }
        let from_bar = resident.is_some_and(|r| r.state.taskbar);
        let fallback = resident.is_some_and(|r| r.state.fallback);
        match action {
            Action::Toggle if !from_panel => {
                if self.expanded {
                    self.close();
                } else {
                    self.sh.check_quiet();
                    self.begin();
                }
            }
            Action::Close => self.close(),
            Action::Quick(show) if from_panel && self.prompt.is_none() => {
                self.quick = show;
                self.dirty();
            }
            Action::Home { taskbar, bottom }
                if from_panel && self.quick && self.prompt.is_none() =>
            {
                // The helper can request one of three supported positions.
                // All persisted values are decided here, never by the pipe.
                let patch = if taskbar {
                    serde_json::json!({"display":"taskbar", "out":false, "taskbarEdge":"bottom"})
                } else {
                    serde_json::json!({
                        "display":"island", "out":false, "islandEmbed":false,
                        "islandEdge": if bottom { "taskbar" } else { "top" }
                    })
                };
                self.keep_explorer = false;
                self.sh.change(patch);
                self.display.invalidate();
                self.dirty();
            }
            Action::Settings if self.prompt.is_none() => {
                if from_panel {
                    if self.quick {
                        crate::hybrid::settings(None);
                    }
                } else if fallback || !self.power.budget(true, false).allow_panel {
                    // The lightweight card has no advanced settings surface.
                    crate::hybrid::settings(None);
                } else {
                    self.sh.check_quiet();
                    self.quick = true;
                    self.begin();
                }
            }
            Action::Start | Action::QuickSettings | Action::Calendar if from_bar => {
                self.close();
                let name = match action {
                    Action::Start => "start",
                    Action::QuickSettings => "quick",
                    _ => "notifications",
                };
                taskbar::taskbar_open(name.into());
            }
            Action::Task(key) | Action::Tray { key, .. } | Action::TrayDouble(key) if from_bar => {
                let tray = match action {
                    Action::Tray { right: true, .. } => Some(scene::TrayPress::Right),
                    Action::Tray { right: false, .. } => Some(scene::TrayPress::Left),
                    Action::TrayDouble(_) => Some(scene::TrayPress::Double),
                    _ => None,
                };
                let hwnd = resident.unwrap().hwnd;
                self.close();
                self.shell.press(self.sh, key, tray, hwnd);
            }
            Action::Jump(session) if (from_panel || fallback) && self.sh.is_visible() => {
                if !session.is_empty() && self.sh.services.runtime.sessions.has_chain(&session) {
                    self.close();
                    let sh = self.sh.clone();
                    crate::spawn_named("native jump", move || {
                        commands::jump_to(&sh, &session);
                    });
                }
            }
            Action::Dismiss { id, app }
                if (from_panel || fallback) && self.valid_prompt(id, app, false) =>
            {
                let p = &self.sh.services.runtime.prompts;
                let done = if app {
                    p.dismiss_app(id)
                } else {
                    p.dismiss(id)
                };
                if done {
                    self.sh.push_asks();
                }
            }
            Action::Answer { id, app, allow } if from_panel && self.valid_prompt(id, app, true) => {
                let p = &self.sh.services.runtime.prompts;
                let name = if allow { "allow" } else { "deny" };
                let (ok, expired) = if app {
                    (p.answer_app(id, name, crate::now_ms()), Vec::new())
                } else {
                    p.answer_at(
                        id,
                        &serde_json::json!({ "action": name }),
                        &crate::i18n::t(self.sh.lang(), "deny.message"),
                        crate::now_ms(),
                    )
                };
                if ok && allow && !app {
                    self.sh.count_today(|today| today.approvals += 1);
                }
                if ok || !expired.is_empty() {
                    self.sh.push_asks();
                }
            }
            _ => (),
        }
    }

    fn valid_prompt(&self, id: u64, app: bool, answering: bool) -> bool {
        let Some((prompt, since)) = self.prompt.as_ref() else {
            return false;
        };
        if !self.expanded
            || !self.sh.is_visible()
            || id != prompt.id
            || app != prompt.app
            || (answering && (!prompt.actionable || since.elapsed() < Duration::from_millis(600)))
        {
            return false;
        }
        let fresh = self.sh.services.runtime.prompts.views();
        fresh.as_array().and_then(|a| a.first()).is_some_and(|v| {
            v["until"].as_u64().is_none_or(|end| end > crate::now_ms())
                && scene::prompt(v).as_ref() == Some(prompt)
        })
    }

    pub(super) fn over_own_window(&self, x: i32, y: i32) -> bool {
        // SAFETY: Windows hit tests the physical point with the actual regions.
        let hit = unsafe { WindowFromPoint(POINT { x, y }) as isize };
        hit != 0
            && (self
                .bridge
                .handles
                .iter()
                .any(|h| h.load(Ordering::Acquire) == hit)
                || self
                    .candidate
                    .as_ref()
                    .is_some_and(|c| c.worker.hwnd == hit))
    }
}
