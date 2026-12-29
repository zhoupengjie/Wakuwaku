// Whether another app is full screen, so she can step aside. Windows only;
// elsewhere it never reports one.
//
// Full screen: the foreground window covers its whole monitor and has no title
// bar, or has one by its style and covers it unmaximised, or lies exactly on
// it (fills). A maximised window has one and goes past the monitor's edges
// or stops at the taskbar, so it is not. Nor is a layer the pointer goes
// through (click_through). And only on a display she is on (on: their rects; none given, any): a
// video full screen on the second display hid her taskbar on the main one
// (the user, 2026-10-13); Windows' own steps aside only on its own display.

use std::sync::Condvar;
use std::time::{Duration, Instant};
use crate::lock::Lock;

// The display an app fills (x, y, width, height).
type Display = (i32, i32, i32, i32);

// One watch from startup through the full-screen thread. A look by the
// desktop widgets must not change which window her taskbar is waiting for.
#[derive(Default)]
pub struct Watch {
    #[cfg(windows)]
    last: Option<(isize, u32)>,
}

// A separate snapshot for her desktop widgets.
pub fn covering(own: &[isize]) -> Option<Display> {
    Watch::default().covering(own)
}

pub fn on(cover: Option<Display>, displays: &[Display]) -> bool {
    cover.is_some_and(|mon| displays.is_empty() || displays.contains(&mon))
}

// Asked to look now: a window came to the front, or the one in front was
// sized (the taskbar's hooks, taskbar/). When it was first asked, until
// looked at: however many asks come meanwhile, one look.
static ASKED: Lock<Option<Instant>> = Lock::new("fullscreen::ASKED", None);
static WAKE: Condvar = Condvar::new();

pub fn ask() {
    let mut asked = ASKED.lock().unwrap();
    if asked.is_none() {
        *asked = Some(Instant::now());
        WAKE.notify_one();
    }
}

// Until asked, or the time is up: when it was asked (None: the time).
pub fn wait(most: Duration) -> Option<Instant> {
    let asked = ASKED.lock().unwrap();
    let (mut asked, _) = asked.wait_timeout_while(&WAKE, most, |a| a.is_none()).unwrap();
    asked.take()
}

#[cfg(windows)]
mod imp {
    use super::{Display, Watch};
    use crate::tasks::{is_cloaked, program_of};
    use crate::win32::{Hwnd, MonitorInfo, Rect, GetClassNameW, GetForegroundWindow, GetMonitorInfoW, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, MonitorFromWindow};

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_LAYERED: u32 = 0x0008_0000;

    // A window the pointer goes through (layered and transparent both: either
    // alone takes the clicks) is a layer over the screen, not an app one uses
    // full screen. Claude's computer use lays one over the whole display as it
    // works (claude.exe, 0x8280028), the front window then: she stepped aside
    // and came back each time, her taskbar flashing (2026-11-03).
    fn click_through(ex: u32) -> bool {
        ex & (WS_EX_LAYERED | WS_EX_TRANSPARENT) == WS_EX_LAYERED | WS_EX_TRANSPARENT
    }

    // A tool window (no button on the taskbar, none in Alt+Tab) in front is
    // a layer over the screen, not an app one uses full screen: a
    // screenshot's, an overlay's. QQ's (QQScreenCapture Window Class,
    // 0x8000080) and Windows' Snipping Tool's (XamlWindow, 0x200188) were
    // taken for one: her top bar and dock stepped aside as the shot began,
    // missing from it, and came back as QQ's own window came to the front
    // (the user, 2026-11-08: QQ截图没办法正常截到顶栏和Dock，一直在争抢/避让).
    // NVIDIA's overlay over a game (0x8080080) leaves her taskbar
    // away only as long as the game underneath still fills its display.
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

    pub(crate) fn tool_window(ex: u32) -> bool {
        ex & WS_EX_TOOLWINDOW != 0
    }

    // The desktop, the taskbars, and task view and Alt+Tab (they cover the screen).
    const SKIP_CLASSES: [&str; 5] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "XamlExplorerHostIslandWindow"];
    // Windows' own, which cover the screen a moment as they open: search
    // (SearchHost's CoreWindow, some 60 ms: the taskbar flashed, #5), Start,
    // the quick settings and notifications.
    const SKIP_PROGRAMS: [&str; 3] = ["searchhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe"];

    const GWL_STYLE: i32 = -16;
    // Two bits, WS_BORDER and WS_DLGFRAME: a title bar is both (titled).
    const WS_CAPTION: u32 = 0x00c0_0000;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    // A title bar, by the window's style: both of WS_CAPTION's bits, as a
    // window has them maximised or not. Either alone is none: a popup with a
    // thin border alone (WS_BORDER) over all of its display is an app full
    // screen all the same. HELLDIVERS 2's (0x94880000, a pixel past the
    // display on every side) was taken for a titled window while either bit
    // was enough, and her taskbar stayed over the game
    // (zhoupengjie/Wakuwaku#63). The style's flags are all in its low 32 bits.
    fn titled(style: u32) -> bool {
        style & WS_CAPTION == WS_CAPTION
    }

    // Whether a window of this style, maximised or not, at this rect (left,
    // top, right, bottom) is full screen on a display at that one: without
    // a title bar, covering all of it (a pixel past it on every side, as
    // HELLDIVERS 2's, is all of it); with one by its style, covering it and
    // not maximised, or laid exactly on it. Kazumi's player full screen
    // (window_manager 0.5.1's setFullScreen) keeps WS_CAPTION, draws no
    // frame (its WM_NCCALCSIZE) and is set to the display's rect, maximised
    // still if it was; her taskbar stayed over its video
    // (zhoupengjie/Wakuwaku#98). Along the top, Windows' own put away and
    // set to hide itself, such a window was moved on to (-11, -11) past
    // every side, as one maximised over the whole display lies (the test
    // VM, 2026-10-30). A window maximised is never exactly on it: its frame
    // goes past the work area's edges.
    fn fills(style: u32, zoomed: bool, r: (i32, i32, i32, i32), m: (i32, i32, i32, i32)) -> bool {
        let covers = r.0 <= m.0 && r.1 <= m.1 && r.2 >= m.2 && r.3 >= m.3;
        if titled(style) {
            r == m || (covers && !zoomed)
        } else {
            covers
        }
    }

    enum View {
        Clear,
        Overlay,
        Full(u32, Display),
    }

    impl Watch {
        pub fn covering(&mut self, own: &[isize]) -> Option<Display> {
            // SAFETY: a plain query. A window gone meanwhile reads as clear.
            let front = unsafe { GetForegroundWindow() } as isize;
            self.look(front, |h| view(h as Hwnd, own))
        }

        // A tool window or one of hers can outlive the game under it. Look
        // again at just that window, not at other apps behind the tool. Its
        // handle could have been given to another process in the meantime.
        fn look(&mut self, front: isize, see: impl Fn(isize) -> View) -> Option<Display> {
            let last = self.last.take();
            let (hwnd, pid, display) = match see(front) {
                View::Clear => return None,
                View::Full(pid, display) => (front, pid, display),
                View::Overlay => {
                    let (hwnd, pid) = last?;
                    match see(hwnd) {
                        View::Full(owner, display) if owner == pid => (hwnd, pid, display),
                        _ => return None,
                    }
                }
            };
            self.last = Some((hwnd, pid));
            Some(display)
        }
    }

    fn view(hwnd: Hwnd, own: &[isize]) -> View {
        // SAFETY: plain user32 calls; the buffers and structs are ours and sized.
        unsafe {
            if hwnd.is_null() {
                return View::Clear;
            }
            if own.contains(&(hwnd as isize)) {
                return View::Overlay;
            }
            let mut name = [0u16; 256];
            let n = GetClassNameW(hwnd, name.as_mut_ptr(), 256).max(0) as usize;
            if SKIP_CLASSES.contains(&String::from_utf16_lossy(&name[..n]).as_str()) {
                return View::Clear;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if click_through(ex) {
                return View::Clear;
            }
            // A tool can take the foreground before it becomes visible
            // (about 100 ms earlier in the VM). Keep checking the game
            // underneath throughout, or her strip flashes over it.
            if tool_window(ex) {
                return View::Overlay;
            }
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return View::Clear;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let mut rect = Rect::default();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return View::Clear;
            }
            let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
            if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
                return View::Clear;
            }
            let m = &info.monitor;
            let mon = (m.left, m.top, m.right - m.left, m.bottom - m.top);
            let covers = fills(style, IsZoomed(hwnd) != 0, (rect.left, rect.top, rect.right, rect.bottom), (m.left, m.top, m.right, m.bottom));
            if !covers || is_cloaked(hwnd) {
                return View::Clear;
            }
            let (pid, program) = program_of(hwnd);
            if pid == 0 || SKIP_PROGRAMS.iter().any(|name| name.eq_ignore_ascii_case(&program)) {
                return View::Clear;
            }
            View::Full(pid, mon)
        }
    }

    // The window in front, for the log: its class, its program's file and
    // its extended style. To tell a screenshot tool's layer over the screen
    // a moment (the taskbar hid and came back, a flash, with every shot,
    // 2026-10-10) from a game full screen, before a rule tells them apart.
    pub fn front() -> String {
        // SAFETY: plain queries with our own buffers of the sizes passed.
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut name = [0u16; 256];
            let n = GetClassNameW(hwnd, name.as_mut_ptr(), 256).max(0) as usize;
            let class = String::from_utf16_lossy(&name[..n]);
            let (_, file) = program_of(hwnd);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            // And the display it covers.
            let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
            let m = &info.monitor;
            // Its class says which program it is: the person's (crash.rs private).
            format!("{} ({file}) exstyle {ex:#x} on ({}, {}, {}, {})", waku_foundation::private(&class), m.left, m.top, m.right - m.left, m.bottom - m.top)
        }
    }

    pub const AVAILABLE: bool = true;

    #[cfg(test)]
    mod tests {
        use super::super::on;
        use super::{click_through, fills, titled, tool_window, View, Watch};

        #[test]
        fn a_tool_in_front_before_it_shows_still_leaves_the_game_in_charge() {
            use crate::win32::{test_window, DestroyWindow, SetWindowLongPtrW};
            use super::{view, GWL_EXSTYLE, WS_EX_TOOLWINDOW};

            let hwnd = test_window();
            let plain = view(hwnd, &[]);
            // SAFETY: only the test's own message window, never shown.
            unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, WS_EX_TOOLWINDOW as isize) };
            let tool = view(hwnd, &[]);
            // SAFETY: created on this thread above.
            unsafe { DestroyWindow(hwnd) };
            assert!(matches!(plain, View::Clear));
            assert!(matches!(tool, View::Overlay));
        }

        #[test]
        fn a_tool_can_outlive_the_game_under_it() {
            let display = (0, 0, 1920, 1080);
            let mut watch = Watch::default();
            assert_eq!(watch.look(1, |_| View::Full(10, display)), Some(display));
            for _ in 0..3 {
                assert_eq!(watch.look(2, |h| if h == 2 { View::Overlay } else { View::Full(10, display) }), Some(display));
            }
            // It closed, hid, was minimized or stopped filling the display.
            assert_eq!(watch.look(2, |h| if h == 2 { View::Overlay } else { View::Clear }), None);
            assert_eq!(watch.look(2, |h| {
                assert_eq!(h, 2);
                View::Overlay
            }), None);
        }

        #[test]
        fn a_new_window_or_another_program_in_front_releases_the_old_one() {
            let display = (0, 0, 1920, 1080);
            let mut watch = Watch::default();
            assert_eq!(watch.look(2, |_| View::Overlay), None);
            watch.look(1, |_| View::Full(10, display));
            assert_eq!(watch.look(2, |h| if h == 2 { View::Overlay } else { View::Full(11, display) }), None);
            watch.look(1, |_| View::Full(10, display));
            assert_eq!(watch.look(3, |_| View::Clear), None);
            assert_eq!(watch.look(2, |h| {
                assert_eq!(h, 2);
                View::Overlay
            }), None);
        }

        #[test]
        fn her_strips_follow_the_last_full_window_on_its_own_display() {
            let main = (0, 0, 1920, 1080);
            let side = (1920, 0, 1280, 720);
            let mut watch = Watch::default();
            watch.look(1, |_| View::Full(10, main));
            watch.look(3, |_| View::Full(12, main));
            let cover = watch.look(2, |h| match h {
                2 => View::Overlay,
                3 => View::Full(12, side),
                _ => panic!("looked behind the last game"),
            });
            assert_eq!(cover, Some(side));
            assert!(!on(cover, &[main]));
            assert!(on(cover, &[main, side]));
            assert!(on(cover, &[]));
            assert!(!on(None, &[]));
        }

        #[test]
        fn a_screenshot_or_an_overlay_changes_nothing() {
            // QQ's screenshot, Windows' Snipping Tool's, NVIDIA's overlay.
            assert!(tool_window(0x0800_0080));
            assert!(tool_window(0x0020_0188));
            assert!(tool_window(0x0808_0080));
            // A game's (GF2, Unity), QQ's own window, a browser's full screen.
            assert!(!tool_window(0x0000_0000));
            assert!(!tool_window(0x0020_0008));
            assert!(!tool_window(0x0000_0100));
        }

        #[test]
        fn a_layer_the_pointer_goes_through_is_no_app() {
            // Computer use's layer over the display (claude.exe, 2026-11-03).
            assert!(click_through(0x0828_0028));
            // Snipping Tool's (a tool window, topmost, no redirection
            // bitmap), NVIDIA's overlay (layered alone), a game's: taken.
            assert!(!click_through(0x0020_0188));
            assert!(!click_through(0x0808_0080));
            assert!(!click_through(0x0000_0010));
            // Claude's own window full screen: layered, not transparent.
            assert!(!click_through(0x0028_0000));
        }

        #[test]
        fn what_fills_a_display() {
            let mon = (0, 0, 2560, 1440);
            // Kazumi's player full screen: WS_OVERLAPPEDWINDOW less the
            // sizing border and the maximise box, shown, on the display's
            // rect (zhoupengjie/Wakuwaku#98).
            assert!(fills(0x10ca_0000, false, mon, mon));
            // Maximised before it went full screen: still so.
            assert!(fills(0x11ca_0000, true, mon, mon));
            // Moved on past every side as one maximised over the whole
            // display lies, but not maximised.
            assert!(fills(0x10ca_0000, false, (-11, -11, 2571, 1451), mon));
            // A pixel short: a window placed, not a full screen.
            assert!(!fills(0x10ca_0000, false, (0, 0, 2560, 1439), mon));
            // A window maximised, its frame past the work area's edges: with
            // the taskbar's room kept, and with none (Windows' own hiding itself).
            assert!(!fills(0x15cf_0000, true, (-11, -11, 2571, 1379), mon));
            assert!(!fills(0x15cf_0000, true, (-11, -11, 2571, 1451), mon));
            // HELLDIVERS 2's, a pixel past it on every side (#63); and a
            // borderless one short of the foot.
            assert!(fills(0x9488_0000, false, (-1, -1, 2561, 1441), mon));
            assert!(!fills(0x9488_0000, false, (0, 0, 2560, 1368), mon));
            // On a display left of the main one.
            assert!(fills(0x10ca_0000, false, (-1920, 0, 0, 1080), (-1920, 0, 0, 1080)));
        }

        #[test]
        fn a_title_bar_is_both_bits() {
            // HELLDIVERS 2's: WS_POPUP, WS_VISIBLE, WS_CLIPSIBLINGS, WS_BORDER
            // and WS_SYSMENU, a thin border and no title bar
            // (zhoupengjie/Wakuwaku#63).
            assert!(!titled(0x9488_0000));
            // A window as most are (WS_OVERLAPPEDWINDOW, shown), and maximised.
            assert!(titled(0x14cf_0000));
            assert!(titled(0x15cf_0000));
            // A plain popup, shown or not; and one with a dialog frame alone.
            assert!(!titled(0x8000_0000));
            assert!(!titled(0x9000_0000));
            assert!(!titled(0x9040_0000));
        }
    }
}

#[cfg(not(windows))]
mod imp {
    impl super::Watch {
        pub fn covering(&mut self, _own: &[isize]) -> Option<super::Display> {
            None
        }
    }

    pub fn front() -> String {
        String::new()
    }

    pub const AVAILABLE: bool = false;
}

pub use imp::{front, AVAILABLE};
