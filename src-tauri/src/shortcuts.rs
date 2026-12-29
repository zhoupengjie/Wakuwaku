// Her prompt follows her onto the desktop. The toggle always goes to
// the island, whose page handles the current open or closed state.
use std::sync::Arc;
use serde_json::json;
use tauri::Emitter;
use waku_shell::shortcuts::{Host, Shortcut};
pub use waku_shell::shortcuts::{failed, pause, start, update};
use crate::{config::Config, Shared};

impl Host for Shared {
    fn log(&self, line: &str) {
        self.log(line);
    }

    fn config(&self) -> Arc<Config> {
        self.config()
    }

    fn settings_open(&self) -> bool {
        self.settings_open()
    }

    fn is_fullscreen(&self) -> bool {
        self.is_fullscreen()
    }

    fn pressed(&self, key: Shortcut) {
        let to = if key != Shortcut::Island && crate::pet::is_shown(self) { "pet" } else { "island" };
        let which = match key {
            Shortcut::Approve => "allow",
            Shortcut::Deny => "deny",
            Shortcut::Island => "island",
        };
        let _ = self.app.emit_to(to, "island:hotkey", json!({ "which": which }));
    }

    fn status(&self, failed: &[String]) {
        let _ = self.app.emit_to("island", "shortcuts:status", json!({ "failed": failed }));
    }

    #[cfg(windows)]
    fn push_settings(&self) {
        self.push_settings();
    }

    #[cfg(target_os = "macos")]
    fn on_main(&self, f: fn()) {
        let _ = self.app.run_on_main_thread(f);
    }
}
