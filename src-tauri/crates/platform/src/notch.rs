use objc2::runtime::AnyObject;
use objc2::{msg_send, sel};
use objc2_foundation::{NSEdgeInsets, NSRect};

// Over the menu bar (NSMainMenuWindowLevel, 24): the status level, as the
// menu bar's own extras and other notch apps are.
const LEVEL: isize = 25;
// The band's height when the screen says none (the menu bar hidden).
const BAND: f64 = 32.0;

// Raised over the menu bar; returns the band's height and the notch's
// width (0 without one), in points: the page's px.
/// # Safety
/// Pass a live NSWindow on its main thread.
pub unsafe fn raise(ns: *mut std::ffi::c_void) -> (f64, f64) {
    // SAFETY: A live NSWindow for the island, on the main thread; the
    // screen's selectors asked first whether it answers them (macOS 12+).
    unsafe {
        let win = &*(ns as *mut AnyObject);
        let _: () = msg_send![win, setLevel: LEVEL];
        let screen: *mut AnyObject = msg_send![win, screen];
        let Some(screen) = screen.as_ref() else { return (BAND, 0.0) };
        let frame: NSRect = msg_send![screen, frame];
        let visible: NSRect = msg_send![screen, visibleFrame];
        let bar = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
        let knows: bool = msg_send![screen, respondsToSelector: sel!(auxiliaryTopLeftArea)];
        if knows {
            let insets: NSEdgeInsets = msg_send![screen, safeAreaInsets];
            let left: NSRect = msg_send![screen, auxiliaryTopLeftArea];
            let right: NSRect = msg_send![screen, auxiliaryTopRightArea];
            if insets.top > 0.0 && left.size.width > 0.0 && right.size.width > 0.0 {
                return (insets.top, frame.size.width - left.size.width - right.size.width);
            }
        }
        (if bar > 0.0 { bar } else { BAND }, 0.0)
    }
}
