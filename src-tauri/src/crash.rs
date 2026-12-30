// Her WebView2 callback belongs to the desktop. Her report and restart
// decisions are shared with the guard in waku-maintenance.
use std::{path::Path, sync::Arc};

use serde_json::Value;
use waku_maintenance::Host;
pub use waku_maintenance::crash::*;
use waku_runtime::{PageEvent, Runtime};

use crate::{config::Config, data, Shared};

impl Host for Shared {
    fn dir(&self) -> &Path { &self.dir }
    fn config(&self) -> Arc<Config> { Shared::config(self) }
    fn runtime(&self) -> &Runtime { &self.services.runtime }
    fn accepts_release(&self) -> bool { cfg!(feature = "mail") && !cfg!(all(windows, feature = "hybrid")) }
    #[cfg(all(windows, feature = "hybrid"))]
    fn restart_flags(&self) -> &'static [&'static str] {
        if crate::hybrid::active() { &[waku_desktop::hybrid::NATIVE_PREVIEW] } else { &["--classic"] }
    }
    fn is_visible(&self) -> bool { Shared::is_visible(self) }
    fn lang(&self) -> &'static str { Shared::lang(self) }
    fn log(&self, line: &str) { Shared::log(self, line) }
    fn change(self: &Arc<Self>, patch: Value) { Shared::change(self, patch) }
    fn push_settings(&self) { Shared::push_settings(self); }
    fn to_pages(&self, event: PageEvent) { Shared::to_pages(self, event) }
    fn quit(self: &Arc<Self>, how: data::Quit, why: &str) { Shared::quit(self, how, why) }
    fn run_on_main(&self, action: impl FnOnce() + Send + 'static) {
        let _ = self.app.run_on_main_thread(action);
    }
}

#[cfg(windows)]
pub fn watch(sh: &Arc<Shared>, window: &tauri::WebviewWindow) {
    if let Err(e) = watch_process(sh, window) {
        sh.log(&format!("crash: {} not watched: {e}", window.label()));
    }
}

#[cfg(not(windows))]
pub fn watch(_sh: &Arc<Shared>, _window: &tauri::WebviewWindow) {}

#[cfg(windows)]
// One of WebView2's processes gone, for this window: told (crash.rs
// webview_failed), and its page loaded again when that says so.
fn watch_process(sh: &Arc<Shared>, window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2ProcessFailedEventArgs2, COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_REASON};
    use webview2_com::ProcessFailedEventHandler;
    use windows_core::Interface;

    let label = window.label().to_string();
    let sh = sh.clone();
    window.with_webview(move |view| {
        // SAFETY: WebView2's own objects, on its thread, as it hands them.
        unsafe {
            let Ok(core) = view.controller().CoreWebView2() else { return };
            let handler = ProcessFailedEventHandler::create(Box::new(move |webview, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
                let mut code = 0i32;
                if let Ok(more) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                    let _ = more.Reason(&mut reason);
                    let _ = more.ExitCode(&mut code);
                }
                if webview_failed(&sh, &label, kind.0, reason.0, code) {
                    if let Some(webview) = webview {
                        let _ = webview.Reload();
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = core.add_ProcessFailed(&handler, &mut token);
        }
    })
}
