// Configuration snapshots and the desktop effects of a settings patch.
use super::*;

impl Shared {
    // Her settings as they are now: a snapshot (config.rs Config, a field
    // each key, read as its kind reads it), the lock let go as it is handed
    // out. Read it once for several keys: they are then of one moment.
    pub fn config(&self) -> Arc<config::Config> {
        self.services.runtime.config()
    }

    // The settings file's object changed by f and written, and a snapshot
    // made of it, all under the lock (two at once each keep the other's).
    // Nothing is told of it: change is the one that redraws.
    pub fn keep_settings(&self, f: impl FnOnce(&mut Map<String, Value>)) {
        self.services.runtime.keep_settings(&self.dir, f);
    }

    pub fn lang(&self) -> &'static str {
        i18n::lang(self.config().lang.as_deref().unwrap_or("auto"))
    }

    pub fn change(self: &Arc<Self>, patch: Value) {
        let Value::Object(patch) = patch else { return };
        let refresh = waku_app::preferences::Refresh::for_patch(&patch);
        self.keep_settings(|settings| settings.extend(patch));
        if refresh.monitor {
            crate::loops::wake_monitor();
        }
        // A window under her island looked for at once (island/ look_under).
        if refresh.stow {
            fullscreen::ask();
        }
        self.redraw();
        tray::refresh_menu(self);
        if refresh.visibility {
            self.apply_visibility();
        }
        if refresh.shortcuts {
            shortcuts::update();
        }
        // Her taskbar on the other displays: its material, its buttons' alignment, her language (bars.rs).
        bars::refresh(self);
        // The desktop's widgets: made or gone as the layout says, told the rest (desk/).
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::refresh() { return; }
        desk::sync(self);
        if refresh.top {
            island::keep_on_top(self);
        }
    }
}
