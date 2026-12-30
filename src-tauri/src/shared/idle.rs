// The quiet interval and process priorities for her desktop and pages.
use super::*;

impl Shared {
    // Nobody at the keyboard or mouse for a while: she holds still, the
    // loops look less often, and Windows may run her on its efficient cores
    // at lower clocks (power.rs). Over the moment anything is touched.
    pub fn is_quiet(&self) -> bool {
        self.quiet.load(Ordering::SeqCst)
    }

    // Looked at by the clock (every second) and by the mouse's own loop.
    pub fn check_quiet(&self) -> bool {
        let after = quiet_after_ms();
        let quiet = after > 0 && power::idle_ms() >= after;
        if self.quiet.swap(quiet, Ordering::SeqCst) != quiet {
            let eco = power::process_eco(quiet);
            // WebView2's processes, where her pages' work is, with her; and
            // their memory (#14).
            let webview_eco = power::webview_eco(quiet);
            let windows = self.app.webview_windows();
            for window in windows.values() {
                crate::webview::webview_memory(window, quiet);
            }
            self.log(&format!("quiet: {quiet} (efficiency mode set: {eco}; for {webview_eco} of WebView2's processes; memory {} for {} pages)", if quiet { "low" } else { "normal" }, windows.len()));
            self.to_pages(PageEvent::Quiet(quiet));
            // The plugins' views on the desktop away while nobody is about.
            desk::views(self);
            crate::loops::wake_monitor();
            // The plugins she runs at their quiet pace, or back to their own.
            plugins::wake();
            if !quiet {
                taskbar::wake();
            }
        }
        // The native preview has neither a browser nor a permanent 3D view.
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::active() { return quiet; }
        self.keep_brisk(quiet);
        quiet
    }

    // Her processes and WebView2's for her pages before others' on the CPU
    // and the GPU while someone is at it and no app is full screen; as any
    // other's while nobody is about (and easy on the power, above) or a game
    // has the screen (power.rs brisk; the user, 2026-11-08: GPU或者CPU高负载的
    // 情况下，Wakuwaku的整个界面很容易卡死). Logged as it changes; done again
    // every half minute meanwhile, WebView2 making processes as her windows
    // come (a list's, the dock's) and Chromium setting a hidden page's lower.
    // Off this thread (the pointer's): it looks through every process.
    fn keep_brisk(&self, quiet: bool) {
        static AT: Lock<(Option<bool>, Option<Instant>)> = Lock::new("shared::AT", (None, None));
        let want = !quiet && !self.is_fullscreen();
        let changed = {
            let mut at = AT.lock().unwrap();
            let changed = at.0 != Some(want);
            let due = want && at.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
            if !changed && !due {
                return;
            }
            *at = (Some(want), Some(Instant::now()));
            changed
        };
        let sh = shared(&self.app);
        std::thread::spawn(move || {
            let said = power::brisk(want);
            if changed {
                sh.log(&format!("priority: {} ({said})", if want { "before others'" } else { "as any other's" }));
            }
        });
    }
}

// Nobody at the keyboard or mouse this long: quiet (Shared::check_quiet).
// WAKUWAKU_QUIET_AFTER_MS, for a test that cannot wait; 0 never.
pub const QUIET_AFTER_MS: u64 = 90_000;

fn quiet_after_ms() -> u64 {
    static AFTER: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *AFTER.get_or_init(|| std::env::var("WAKUWAKU_QUIET_AFTER_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(QUIET_AFTER_MS))
}
