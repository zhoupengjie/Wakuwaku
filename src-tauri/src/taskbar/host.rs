// The taskbar can ask for work on the main thread. It must never wait
// for it: on shutdown the main thread waits for the native loop to exit.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{Emitter, Manager};
use waku_taskbar::{Bounds, Delivery, Event, Host, Target};

use crate::{bars, config::Config, island, Shared};

impl Host for Shared {
    fn retain(&self) -> Arc<dyn Host> {
        crate::shared(&self.app)
    }

    fn dir(&self) -> &Path {
        &self.dir
    }

    fn config(&self) -> Arc<Config> {
        self.config()
    }

    fn set_pins(&self, pins: Vec<Value>) {
        crate::shared(&self.app).change(json!({ "taskbarPinned": pins }));
    }

    fn log(&self, line: &str) {
        self.log(line);
    }

    fn is_quiet(&self) -> bool {
        self.is_quiet()
    }

    fn jump_targets(&self) -> Vec<Target> {
        self.services.runtime.sessions.jump_targets()
    }

    fn displays(&self) -> Vec<Bounds> {
        self.displays()
    }

    fn own_windows(&self) -> Vec<isize> {
        self.own_windows()
    }

    fn island_hwnd(&self) -> isize {
        island::hwnd(self)
    }

    fn scale(&self) -> f64 {
        island::scale(self)
    }

    fn shown(&self) -> bool {
        self.home() == "taskbar" && island::is_shown(self)
    }

    fn keyboard(&self, on: bool) -> bool {
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::active() { return crate::hybrid::keyboard(on); }
        let Some(win) = self.app.get_webview_window("island") else { return false };
        self.set_keyboard(&win, on);
        true
    }

    fn main_windows(&self, all: &Value) -> Value {
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::active() { return crate::hybrid::buttons(self, all); }
        bars::for_main(self, all)
    }

    fn on_main(&self, work: fn()) {
        let _ = self.app.run_on_main_thread(work);
    }

    fn allow_wallpaper(&self, file: &Path) {
        let _ = self.app.asset_protocol_scope().allow_file(file);
    }

    fn read_papers(&self) {
        bars::read_papers(self);
    }

    fn reclaim_bar(&self) -> Option<Bounds> {
        island::reclaim_bar(self)
    }

    fn take_strip_again(&self) {
        island::take_strip_again(self);
    }

    fn keep_work(&self, eager: bool) {
        bars::keep_work(self, eager);
    }

    fn apply_visibility(&self) {
        island::apply_visibility(&crate::shared(&self.app));
    }

    fn give_up(&self) {
        let sh = crate::shared(&self.app);
        crate::shared::set_display(&sh, "island");
        // The island settled in its new home first.
        std::thread::sleep(Duration::from_secs(2));
        let lang = sh.lang();
        let (words, label) = (crate::i18n::t(lang, "taskbar.tug"), crate::i18n::t(lang, "taskbar.tugTap"));
        sh.to_pages(waku_runtime::PageEvent::Nudge(json!({ "id": "taskbar-tug", "icon": "flag", "words": words, "label": label, "value": "", "private": false, "open": { "tab": "look" } })));
    }

    fn publish(&self, event: Event<'_>) {
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::shell_event(&event) { return; }
        match event {
            Event::Windows(list, delivery) => {
                let _ = self.app.emit_to("island", "taskbar:windows", self.main_windows(list));
                if delivery == Delivery::Update {
                    bars::refresh(self);
                }
            }
            Event::Keys(now, delivery) => {
                let _ = self.app.emit_to("island", "taskbar:keys", now);
                if delivery == Delivery::Update {
                    bars::keys(self, now);
                }
            }
            Event::Press(x, y) => {
                let ((ox, oy), sf) = island::origin(self);
                let _ = self.app.emit_to("island", "taskbar:press", json!({ "x": (x - ox) as f64 / sf, "y": (y - oy) as f64 / sf }));
                bars::pressed(self, (x, y));
            }
            Event::Start(open) => {
                let _ = self.app.emit_to("island", "taskbar:start", json!({ "open": open }));
                bars::start_seen(self, open);
            }
            Event::Wallpaper(paper) => {
                let _ = self.app.emit_to("island", "taskbar:wallpaper", paper);
            }
            Event::Look(look) => {
                let _ = self.app.emit_to("island", "taskbar:look", look);
            }
            Event::ImeIcons(icons) => {
                let _ = self.app.emit_to("island", "taskbar:imeIcons", icons);
            }
            Event::Tray(tray) => {
                let _ = self.app.emit_to("island", "taskbar:tray", tray);
            }
            Event::Focus(focus) => {
                let _ = self.app.emit_to("island", "taskbar:focus", focus);
            }
        }
    }
}
