//! AppKit's non-activating popup only takes clicks inside her pill.
//! The window's own mouse-move stream stops when it ignores mouse events.
use super::Shape;
use gpui::Window;
use objc2_app_kit::NSView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::io;

#[derive(Default)]
pub struct Native;

impl Native {
    pub fn sync(&mut self, window: &Window, shape: Shape) -> io::Result<bool> {
        let handle =
            HasWindowHandle::window_handle(window).map_err(|e| io::Error::other(e.to_string()))?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return Err(io::Error::other("Expected an AppKit view"));
        };
        // SAFETY: the view belongs to this live GPUI window. The call is
        // confined to the app's main thread and we never keep its pointer.
        let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        let panel = view
            .window()
            .ok_or_else(|| io::Error::other("No AppKit panel"))?;
        let p = panel.mouseLocationOutsideOfEventStream();
        let bounds = window.viewport_size();
        let x = p.x as f32 - f32::from(bounds.width) / 2.;
        let y = f32::from(bounds.height) - p.y as f32 - super::TOP;
        let over = shape.contains(x, y);
        if panel.ignoresMouseEvents() == over {
            panel.setIgnoresMouseEvents(!over);
        }
        Ok(over)
    }
}
