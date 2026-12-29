// The desktop decides what to draw if Windows refuses the acrylic, and
// when the dock can switch from its solid background to glass.
use crate::Shared;
use waku_shell::backplate::{self as native, Feedback};
pub use waku_shell::backplate::{again, available, dock_in, hide, on_screen, Plate};

fn listen(sh: &Shared) {
    native::listen(|| {
        let app = sh.app.clone();
        move |event| {
            let sh = crate::shared(&app);
            match event {
                Feedback::Refused => {
                    sh.log("plate: Windows refused the acrylic; the ground deepens instead");
                    sh.redraw();
                    crate::bars::refresh(&sh);
                }
                Feedback::DockReady => crate::bars::plate_in(&sh),
            }
        }
    });
}

// The plate under her island's window as the page wishes it, faded in over
// fade_ms; none: faded out and hidden.
pub fn set(sh: &Shared, plate: Option<Plate>, fade_ms: u32) {
    listen(sh);
    // Her island's window hidden (an app full screen, hideInFullscreen; the
    // taskbar her home): the wish kept, nothing shown till it is again
    // (again). The page, hidden with it, still asks: opened by itself for
    // an ending, a blur with nothing over it stood on the screen.
    crate::island::with_shown(sh, |under, shown| native::wish(plate, under, fade_ms.min(1000), shown));
}

// The dock's (bars.rs dock_glass): under its window (under), faded in over
// fade_ms; none, faded out (fade_ms) and hidden.
pub fn dock(sh: &Shared, plate: Option<Plate>, under: isize, fade_ms: u32) {
    listen(sh);
    native::dock(plate, under, fade_ms);
}
