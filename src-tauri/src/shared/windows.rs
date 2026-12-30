// Display snapshots and her windows' handles, focus and visibility.
use super::*;

impl Shared {
    pub fn screens(&self) -> screen::Screens {
        self.screens.lock().unwrap().clone()
    }

    // The displays read again (loops.rs ticker): whether their work areas
    // changed.
    pub fn put_screens(&self, screens: screen::Screens) -> bool {
        let mut now = self.screens.lock().unwrap();
        let moved = now.areas != screens.areas;
        *now = screens;
        moved
    }

    // Whether the settings are open in her home now.
    pub fn settings_open(&self) -> bool {
        self.island.lock().unwrap().settings_open
    }

    // Our windows' handles (own_window): never another app's.
    pub fn own_windows(&self) -> Vec<isize> {
        #[allow(unused_mut)]
        let mut own = self.own.lock().unwrap().clone();
        #[cfg(all(windows, feature = "hybrid"))]
        crate::hybrid::own_windows(&mut own);
        own
    }

    pub fn is_own(&self, hwnd: isize) -> bool {
        self.own.lock().unwrap().contains(&hwnd)
    }

    // Another app is full screen (watched always: look_fullscreen).
    // The displays she is on (x, y, w, h): her island's or taskbar's, and
    // hers while she is out. An app full screen on another is none of hers.
    pub fn displays(&self) -> Vec<(i32, i32, i32, i32)> {
        let mut on: Vec<(i32, i32, i32, i32)> = island::display(self).into_iter().collect();
        if let Some(mon) = pet::is_shown(self).then(|| pet::display(self)).flatten() {
            if !on.contains(&mon) {
                on.push(mon);
            }
        }
        on
    }

    pub fn is_fullscreen(&self) -> bool {
        self.by_fullscreen.load(Ordering::SeqCst)
    }

    // An app full screen already as she starts (desktop.rs setup), before her
    // home first shows.
    pub fn starts_full_screen(&self) {
        self.by_fullscreen.store(true, Ordering::SeqCst);
    }

    // Her home: 'island' or 'taskbar' (island/).
    // Her home as her windows have it: the island, or the taskbar, which the
    // top bar and the dock are too (display split: island/ is_split).
    pub fn home(&self) -> &'static str {
        self.config().home()
    }

    // A window of hers, just made: known as hers, and with no frame to draw
    // (frameless.rs), on the main thread that has it, ahead of anything that
    // would show it (her page, not ready for a good while yet).
    pub fn own_window(&self, _win: &WebviewWindow) {
        #[cfg(windows)]
        if let Some(hwnd) = crate::main_wait::hwnd(&_win) {
            self.own.lock().unwrap().push(hwnd);
            let _ = _win.run_on_main_thread(move || frameless::keep(hwnd));
        }
    }

    // Show a window of hers. Once created, a Tauri window shows activated
    // (SW_SHOW): the active one of this app, and the foreground one if this
    // app had it (the settings open). Neither is the person clicking
    // elsewhere, so the island ignores the loss of focus for a moment; and
    // open settings get the keyboard straight back.
    pub fn show_window(&self, win: &WebviewWindow) {
        self.shuffle_until.store(now_ms() + 500, Ordering::SeqCst);
        let _ = win.show();
        if self.settings_open() && win.label() != "island" {
            if let Some(island) = self.app.get_webview_window("island") {
                let _ = island.set_focus();
            }
        }
    }

    pub fn is_shuffling(&self) -> bool {
        now_ms() < self.shuffle_until.load(Ordering::SeqCst)
    }

    // A window of hers takes the keyboard (the settings, a box to type in),
    // or lets go of it: then the window that had it before gets it back, if
    // hers still has it (a click elsewhere already moved it on).
    pub fn set_keyboard(&self, window: &WebviewWindow, on: bool) {
        #[cfg(windows)]
        let mine = crate::main_wait::hwnd(&window).unwrap_or(0);
        #[cfg(not(windows))]
        let mine = 0isize;
        if on {
            let before = focus::foreground();
            if before != mine && !self.is_own(before) {
                *self.prev_focus.lock().unwrap() = before;
            }
            let _ = window.set_focusable(true);
            // To the front by borrowing the input of the window there
            // (jump::bring_window): taken after Win came up (winkeys.rs), the
            // foreground was not hers to take, and tao's way (an Alt pressed
            // for it) went to the window in front, its menu bar opened, the
            // keyboard left there (with Narrator on, 2026-10-14).
            #[cfg(windows)]
            crate::agents::jump::bring_window(mine);
            let _ = window.set_focus();
        } else {
            let _ = window.set_focusable(false);
            let prev = *self.prev_focus.lock().unwrap();
            if focus::foreground() == mine {
                focus::set_foreground(prev);
            }
        }
        self.log(&format!("{}: keyboard {}", window.label(), if on { "taken" } else { "let go" }));
    }
}
