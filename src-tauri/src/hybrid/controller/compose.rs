//! Project one consistent service snapshot into the resident and the full panel.
use super::*;

impl Controller<'_> {
    pub(super) fn compose(&mut self, now: Instant) {
        if !crate::hybrid::supported(self.sh) {
            self.failed = true;
            return;
        }
        let area = island::home_area(self.sh);
        // A tiny virtual display cannot fit usable task and tray hit targets.
        // Use the compact island there without taking the Windows strip.
        let taskbar = self.sh.home() == "taskbar"
            && !self.keep_explorer
            && area.is_none_or(|a| f64::from(a.mon.2) >= 320.0 * a.sf);
        if taskbar && self.resident.is_none() {
            taskbar::look_for_other(self.sh.as_ref());
        }
        let visible = area.is_some() && island::is_shown(self.sh);
        let power_changed = self.bridge.power_changed.swap(false, Ordering::AcqRel);
        if power_changed {
            // Docking may have changed both the charger and the active output.
            self.display.invalidate();
        }
        let refresh_system = now >= self.next_power || power_changed;
        if refresh_system {
            self.power = power::read();
            self.next_power = now + Duration::from_secs(15);
        }
        // Input can arrive before the idle sampler observes a wake. Only
        // entering quiet mode should collapse an existing ordinary panel.
        let quiet = self.sh.is_quiet();
        let became_quiet = quiet && !self.quiet;
        self.quiet = quiet;
        let budget = self.power.budget(visible, quiet);
        if self.budget != Some(budget) {
            self.sh.log(&format!(
                "native UI: budget {:?}, fps {}, network {:?}, visible {visible}",
                budget.power, budget.fps, budget.network
            ));
            self.budget = Some(budget);
            self.next_net = now;
        }
        if !visible {
            // Also covers a display disappearing or an ask arriving during
            // the transition, without a second visibility notification.
            self.sh.release_unseen_prompts();
            if self.expanded {
                self.close();
            }
            self.traffic.suspend();
            self.prompt = None;
            self.next_net = now + Duration::from_secs(60);
            self.next_clock = self.next_net;
            // Preserve the work area during a game. A change in ownership
            // while already hidden still requires releasing the shell.
            let held = taskbar
                && taskbar::is_up()
                && area.is_some()
                && self.sh.is_fullscreen()
                && !taskbar::waiting();
            if !held {
                island::native_surface(self.sh, None);
            }
            if let Some(r) = &mut self.resident {
                if r.state.visible {
                    if held {
                        self.sh.island.lock().unwrap().shown = false;
                    }
                    let state = State {
                        visible: false,
                        taskbar,
                        bottom: r.state.bottom,
                        scale: r.state.scale,
                        rect: r.state.rect,
                        ..State::default()
                    };
                    if !r.update(state, &mut self.sequence) {
                        self.failed = true;
                    }
                    self.sh.log(if held {
                        "native UI: hidden, reserved strip retained"
                    } else {
                        "native UI: hidden"
                    });
                }
            }
            return;
        }
        let area = area.unwrap();
        if self.area != Some(area) {
            self.area = Some(area);
            self.display.invalidate();
        }
        if let Some(interval) = budget.network.filter(|_| taskbar) {
            if now >= self.next_net {
                self.traffic.read(now);
                self.next_net = now + interval;
            }
        } else {
            self.traffic.suspend();
            self.next_net = now + Duration::from_secs(60);
        }

        self.next_clock = now + Duration::from_millis(60_000 - crate::now_ms() % 60_000);
        let shell_changed = self.bridge.shell_changed.swap(false, Ordering::AcqRel);
        if refresh_system || self.resident.as_ref().is_none_or(|r| !r.state.visible) {
            // An island alone has no taskbar thread to send her a Look event.
            self.shell.dark = !waku_platform::wallpaper::look().0;
        }
        if taskbar && (shell_changed || self.resident.as_ref().is_none_or(|r| !r.state.taskbar)) {
            let tray = self.bridge.tray.lock().unwrap().clone();
            self.shell.update(
                &crate::hybrid::buttons(self.sh, &taskbar::windows_now()),
                &tray,
            );
        }
        let mut state = scene::snapshot(self.sh);
        let first = state.prompts.first();
        if first != self.prompt.as_ref().map(|(p, _)| p) {
            self.prompt = first.cloned().map(|p| (p, now));
            if first.is_some() {
                self.quick = false;
                self.begin();
            }
        }
        if became_quiet && self.expanded && first.is_none() {
            self.close();
        }
        if !budget.allow_panel {
            self.display.invalidate();
            if self.panel.is_some() || self.candidate.is_some() {
                self.bridge.handles[1].store(0, Ordering::Release);
                self.candidate = None;
                self.panel = None;
            }
            self.fallback = self.expanded;
        } else if self.expanded && self.backoff.is_some_and(|t| now >= t) {
            // Keep the fallback until the new panel has presented.
            self.backoff = None;
            self.display.invalidate();
        }
        state.taskbar = taskbar;
        state.scale = area.sf as f32;
        state.bottom = taskbar || self.sh.config().island_edge.as_deref() == Some("taskbar");
        state.dark = self.shell.dark;
        state.fps = budget.fps;
        state.power = budget.power;
        state.battery = self.power.percent;
        state.charging = self.power.charging;
        state.visible = true;
        state.expanded = self.expanded;
        state.fallback = self.expanded && self.fallback;
        state.down.clone_from(&self.traffic.down);
        state.up.clone_from(&self.traffic.up);

        let layout = Layout::for_area(area, taskbar, state.bottom, state.fallback);
        state.rect = layout.resident;
        let panel = if self.expanded && budget.allow_panel {
            let mut view = state.clone();
            view.quick = self.quick;
            view.rect = Layout::for_area(area, taskbar, state.bottom, false).panel;
            view.fallback = false;
            // Size a short list to its rows. Keep a full page for prompts.
            let rows = view.sessions.len();
            let logical = if view.quick || !view.prompts.is_empty() {
                400
            } else {
                match rows {
                    0 => 312,
                    1 => 211,
                    2 => 274,
                    3 => 337,
                    _ => 400,
                }
            };
            let height = view.rect.h.min((logical as f64 * area.sf).round() as i32);
            if view.bottom {
                view.rect.y += view.rect.h - height;
            }
            view.rect.h = height;
            Some(view)
        } else {
            None
        };
        // Submit her status before CreateProcess, which on a cold launch
        // can take longer than the first render itself.
        state.preparing = panel.is_some() && self.panel.is_none() && !state.fallback;
        if taskbar {
            self.shell.populate(&mut state);
        }
        // An approval belongs to the full panel alone. The resident needs
        // only the source and title to direct the user back to the caller.
        for prompt in &mut state.prompts {
            prompt.actionable = false;
            prompt.detail.clear();
        }
        if let Some(r) = self.resident.as_mut() {
            if !r.update(state, &mut self.sequence) {
                self.failed = true;
            } else if r.hwnd != 0
                && r.awaiting_layout.is_none()
                && r.state.taskbar
                && (!taskbar::is_up() || self.sh.island.lock().unwrap().bar_for.is_none())
                && !self.publish_resident()
            {
                self.keep_explorer = true;
                self.dirty();
            }
        } else {
            self.sequence += 1;
            state.revision = self.sequence;
            match Worker::start(
                &self.base,
                Role::Resident,
                self.sequence,
                None,
                state,
                self.bridge.tx.clone(),
            ) {
                Ok(worker) => self.resident = Some(worker),
                Err(e) => {
                    self.sh
                        .log(&format!("native UI: unable to start resident ({e})"));
                    self.failed = true;
                }
            }
        }
        if let Some(view) = panel.filter(|_| !self.failed) {
            self.route(view, area, now);
        }
    }

    // A taskbar must be protected before Explorer is hidden. If the guard
    // or the registration fails, keep a small island above the stock shell.
    pub(super) fn publish_resident(&self) -> bool {
        let Some(r) = self.resident.as_ref() else {
            return false;
        };
        let sh = self.sh;
        if r.state.taskbar && !crate::shell::spawn_guard(&sh.dir.join("taskbar.json")) {
            sh.log("native UI: guard unavailable, keeping Explorer");
            return false;
        }
        island::native_surface(sh, Some((r.hwnd, &r.state)));
        if r.state.taskbar
            && !taskbar::waiting()
            && island::is_shown(sh)
            && (!taskbar::is_up() || sh.island.lock().unwrap().bar_for.is_none())
        {
            sh.log("native UI: strip unavailable, returning Explorer");
            island::native_surface(sh, None);
            return false;
        }
        true
    }
}
