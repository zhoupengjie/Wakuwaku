// Her island owns the page, the taskbar owns the native parent and overlay.
pub use waku_desktop::embed::Laid;

#[cfg(windows)]
use waku_taskbar::embed as imp;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use crate::{island::{self, Side}, Shared};

#[cfg(windows)]
impl imp::Host for Shared {
    fn log(&self, line: &str) {
        self.log(line);
    }

    fn parenting(&self) -> Option<imp::Parenting> {
        island::parenting(self)
    }

    fn embedding_wanted(&self) -> bool {
        island::embedding_wanted(self)
    }

    fn over_wanted(&self) -> bool {
        island::over_wanted(self)
    }

    fn home_monitor(&self) -> Option<waku_taskbar::Bounds> {
        island::home_area(self).map(|a| a.mon)
    }

    fn hwnd(&self) -> isize {
        island::hwnd(self)
    }

    fn side_wanted(&self) -> Side {
        island::side_wanted(self)
    }

    fn closed_size(&self) -> Option<(f64, f64, f64)> {
        island::closed_size(self)
    }

    fn in_use(&self) -> bool {
        island::in_use(self)
    }

    fn set_capsule(self: &Arc<Self>, laid: Laid) {
        island::set_capsule(self, laid);
    }

    fn restart(self: &Arc<Self>) {
        match crate::updates::start_again(self.as_ref(), "the island's window gone with Explorer's taskbar") {
            Ok(()) => self.quit(crate::data::Quit::Wakeable, "her restart, the island's window gone with Explorer's taskbar"),
            Err(e) => self.log(&format!("island: could not start anew: {e}")),
        }
    }
}

pub fn apply(sh: &crate::Shared) {
    imp::apply(sh);
}

#[cfg(not(windows))]
mod imp {
    use std::sync::Arc;

    use crate::Shared;

    pub fn start(_sh: &Arc<Shared>) {}
    pub fn look_soon() {}
    pub fn stop() {}
    pub fn is_parented() -> bool {
        false
    }
    pub fn is_window(hwnd: isize) -> bool {
        hwnd != 0
    }
    pub fn lay_child(_pos: (i32, i32), _size: (i32, i32)) {}
    pub fn apply(_sh: &Shared) {}
    pub fn where_() -> serde_json::Value {
        serde_json::Value::Null
    }
}

pub use imp::{ is_parented, is_window, lay_child, look_soon, start, stop, where_};
