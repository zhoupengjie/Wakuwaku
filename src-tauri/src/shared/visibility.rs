// When she yields to a full-screen app and when she comes back.
use super::*;

impl Shared {
    // Where a prompt can be answered: her up, or, put away only by an app
    // full screen on her display, her taskbar still up on another (bars.rs),
    // whose capsule shows it waiting and brings up her island for it. Else
    // nobody can answer here, and the terminal has it at once (server.rs,
    // apply_visibility); it had them even while her capsule on another
    // display showed (the test session, 2026-10-13).
    pub fn asks_seen(&self) -> bool {
        self.is_visible() || (!self.hidden.load(Ordering::SeqCst) && !self.config().dnd && self.is_fullscreen() && bars::any_shown())
    }

    pub fn is_visible(&self) -> bool {
        let config = self.config();
        !self.hidden.load(Ordering::SeqCst) && !config.dnd && !(config.hide_in_fullscreen && self.by_fullscreen.load(Ordering::SeqCst))
    }

    // Another app full screen or no longer: she (and the taskbar, as Windows'
    // own does) steps aside or comes back. Looked at on a thread of its own
    // (setup): at once when a window comes to the front or the one in front
    // changes its size (fullscreen::ask, from the taskbar's hooks), else
    // every 1.5 s. Never on the taskbar's thread: the strip shown again from
    // there waited on the main thread while that waited on it, and coming
    // back after an app full screen took 3.8 s (2026-10-10). Every look
    // logged for 10 s after a change: asked how, and what it saw. Watched
    // whatever the settings say: her island left up over an app full screen
    // (hideInFullscreen off) still plays no flow light's ring over it
    // (island.ts), told so as it changes (pet:full-screen).
    pub fn look_fullscreen(self: &Arc<Self>, asked: Option<Instant>) {
        static CHANGED: Lock<Option<Instant>> = Lock::new("shared::CHANGED", None);
        let watching = fullscreen::AVAILABLE;
        let own = self.own_windows();
        let cover = if watching { fullscreen::covering(&own) } else { Some(None) };
        // Her taskbar on the other displays steps aside on its own display alone.
        if let Some(cover) = cover {
            bars::full_screen(self, cover);
        }
        let on = self.displays();
        let is_full = cover.map(|c| c.is_some_and(|mon| on.is_empty() || on.contains(&mon)));
        let how = match asked {
            Some(at) => format!("event, {} ms after", at.elapsed().as_millis()),
            None => "timer".to_string(),
        };
        let changed = is_full.is_some_and(|f| self.by_fullscreen.swap(f, Ordering::SeqCst) != f);
        if !changed {
            if CHANGED.lock().unwrap().is_some_and(|at| at.elapsed() < Duration::from_secs(10)) {
                let saw = is_full.map_or("one of hers in front".to_string(), |f| f.to_string());
                self.log(&format!("full screen looked at ({how}): {saw}"));
            }
            return;
        }
        *CHANGED.lock().unwrap() = Some(Instant::now());
        let is_full = is_full == Some(true);
        // What is in front either way: back, which window it was (Start over
        // a game, or another program) tells why the taskbar came back.
        let which = format!(", {}", fullscreen::front());
        let which = format!("{which}; hers on {:?}", self.displays());
        self.log(&format!("another app full screen: {is_full}{which} ({how})"));
        let _ = self.app.emit_to("island", "pet:full-screen", json!({ "on": is_full }));
        let t = Instant::now();
        self.apply_visibility();
        shortcuts::update();
        self.log(&format!("full screen: {} in {} ms", if is_full { "stepped aside" } else { "back" }, t.elapsed().as_millis()));
    }

    pub fn apply_visibility(self: &Arc<Self>) {
        pet::apply_visibility(self);
        island::apply_visibility(self);
        // Out of sight, nobody can answer here: the terminal has them.
        if !self.asks_seen() {
            let n = self.services.runtime.prompts.dismiss_all();
            if n > 0 {
                self.log(&format!("{n} prompt(s) handed to the terminal: out of sight"));
            }
            // Another program's: it asks its own way (app_asks.rs "away").
            let apps = self.services.runtime.prompts.clear_apps("away");
            if apps > 0 {
                self.log(&format!("{apps} app ask(s) let go: out of sight"));
            }
            // A code come by mail is a minute's thing: gone, not kept for later.
            #[cfg(feature = "mail")]
            let codes = mail::codes::clear();
            #[cfg(not(feature = "mail"))]
            let codes = 0;
            if n > 0 || apps > 0 || codes > 0 {
                self.push_asks();
            }
        }
        tray::refresh(self);
        // Back in sight: the pomodoro's count and the dev servers at their
        // own pace again, not the slower one kept while unseen.
        plugins::wake();
    }

    pub fn set_hidden(self: &Arc<Self>, is_hidden: bool) {
        self.hidden.store(is_hidden, Ordering::SeqCst);
        self.apply_visibility();
        tray::refresh_menu(self);
        self.push_settings();
    }
}

// The island's own animation of taking her in, before she counts as in.
const ABSORB_MS: u64 = 380;

// --- Where she is -----------------------------------------------------------------

// A new home: the island, the taskbar, or the top bar and the dock (she goes into it).
pub fn set_display(sh: &Arc<Shared>, display: &str) {
    let config = sh.config();
    if config.display.as_deref() == Some(display) && !config.out {
        return;
    }
    if config.out {
        pet::hide_now(sh);
    }
    sh.change(json!({ "display": display, "out": false }));
}

// Out on the desktop where she was last left, or back home, from the menu.
pub fn set_out(sh: &Arc<Shared>, out: bool) {
    if sh.config().out == out {
        return;
    }
    if out {
        pet::return_to_spot(sh);
    }
    sh.change(json!({ "out": out }));
}

// Brought back close to the island: it takes her in from where she is.
pub fn absorb(sh: &Arc<Shared>, point: (i32, i32)) {
    sh.log(&format!("absorbed from {point:?}"));
    pet::hide_now(sh);
    island::absorb(sh, point);
    let sh = sh.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ABSORB_MS));
        sh.change(json!({ "out": false }));
        sh.island.lock().unwrap().absorbing = false;
        sh.apply_visibility();
    });
}

// Started again while running, or "back to the corner": find her.
pub fn come_home(sh: &Arc<Shared>) {
    sh.hidden.store(false, Ordering::SeqCst);
    if sh.config().out {
        pet::come_home(sh);
    }
    sh.apply_visibility();
    tray::refresh_menu(sh);
}
