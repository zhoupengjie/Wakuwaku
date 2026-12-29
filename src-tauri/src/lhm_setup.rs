// Desktop effects used when she inspects or installs LibreHardwareMonitor.
use std::{path::Path, sync::Arc};
use serde_json::{json, Value};
use waku_monitor::lhm_setup::Host;
pub use waku_monitor::lhm_setup::{act, admin, view, ADMIN_FLAG};

use crate::{shared, Shared};

impl Host for Shared {
    fn host(&self) -> Arc<Self> { shared(&self.app) }
    fn dir(&self) -> &Path { &self.dir }
    fn monitor(&self) -> Value { self.config().monitor.clone() }
    fn set_monitor(&self, monitor: Value) {
        crate::settings::apply_patch(&self.host(), &json!({ "monitor": monitor }));
    }
    fn push_settings(&self) { Shared::push_settings(self) }
    fn log(&self, message: &str) { Shared::log(self, message) }

    #[cfg(windows)]
    fn owner(&self) -> isize {
        use tauri::Manager;
        self.app.get_webview_window("island").and_then(|w| crate::main_wait::hwnd(&w)).unwrap_or(0)
    }

    #[cfg(not(windows))]
    fn owner(&self) -> isize { 0 }
}
