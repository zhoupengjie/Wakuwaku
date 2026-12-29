//! Her popup stays in its own window. No appbar, Explorer changes or global hooks.
use super::Shape;
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{io, mem::size_of};
use waku_shell::fullscreen::{self, Watch};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        ClientToScreen, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, SetWindowRgn,
    },
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_EX_NOACTIVATE, WindowFromPoint,
    },
};

#[derive(Default)]
pub struct Native {
    watch: Watch,
    hidden: bool,
    clip: Option<Clip>,
}

#[derive(PartialEq, Debug)]
struct Clip {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    diameter: i32,
}

impl Clip {
    fn new(shape: Shape, scale: f32, width: i32, offset: (i32, i32)) -> Self {
        let physical = |n: f32| (n * scale).round() as i32;
        let w = physical(shape.width);
        Self {
            x: offset.0 + (width - w) / 2,
            y: offset.1 + physical(super::TOP),
            w,
            h: physical(shape.height),
            diameter: physical(2.0 * shape.radius),
        }
    }
}

impl Native {
    pub fn sync(&mut self, window: &Window, shape: Shape) -> io::Result<bool> {
        let handle =
            HasWindowHandle::window_handle(window).map_err(|e| io::Error::other(e.to_string()))?;
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return Err(io::Error::other("Expected a Win32 window"));
        };
        let hwnd = raw.hwnd.get() as HWND;
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: her own live HWND on GPUI's UI thread. The queries write
        // into distinct stack values. No handle escapes this window update.
        unsafe {
            let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(screen, &mut monitor) == 0
                || GetWindowRect(hwnd, &mut rect) == 0
                || GetClientRect(hwnd, &mut client) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if self.clip.is_none() {
                // GPUI accounts for a resize frame even on this undecorated
                // popup. Align the client origin to the actual display.
                let m = monitor.rcMonitor;
                let dx = m.left + (m.right - m.left - client.right) / 2 - origin.x;
                let dy = m.top - origin.y;
                if (dx != 0 || dy != 0)
                    && SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        rect.left + dx,
                        rect.top + dy,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                let no_activate = WS_EX_NOACTIVATE as isize;
                let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | no_activate);
                if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & no_activate == 0 {
                    return Err(io::Error::other("Could not disable activation"));
                }
            }
        }
        // Keep only the rounded island in her hit region. Transparent pixels
        // elsewhere belong to the window underneath, even in another process.
        let clip = Clip::new(
            shape,
            window.scale_factor(),
            client.right,
            (origin.x - rect.left, origin.y - rect.top),
        );
        if self.clip.as_ref() != Some(&clip) {
            let Clip {
                x,
                y,
                w,
                h,
                diameter,
            } = clip;
            // SAFETY: Windows takes ownership only on successful SetWindowRgn.
            unsafe {
                let region = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, diameter, diameter);
                if region.is_null() {
                    return Err(io::Error::other("Could not create her island region"));
                }
                if SetWindowRgn(hwnd, region, 1) == 0 {
                    DeleteObject(region);
                    return Err(io::Error::other("Could not apply her island region"));
                }
            }
            self.clip = Some(clip);
        }

        let m = monitor.rcMonitor;
        let display = (m.left, m.top, m.right - m.left, m.bottom - m.top);
        let hide = fullscreen::on(self.watch.covering(&[raw.hwnd.get()]), &[display]);
        if hide != self.hidden {
            // SAFETY: show only her own popup, never activate it over the game.
            unsafe { ShowWindow(hwnd, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
            self.hidden = hide;
        }
        // A fast exit from the rounded region can miss GPUI's leave
        // event. The top window at the real cursor also respects occlusion.
        let mut cursor = POINT::default();
        // SAFETY: one point in our own buffer, no handles kept.
        Ok(!hide && unsafe { GetCursorPos(&mut cursor) != 0 && WindowFromPoint(cursor) == hwnd })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn her_region_is_centered_on_the_client_in_physical_pixels() {
        for scale in [1., 1.25, 1.5, 2.] {
            let width = (760. * scale) as i32;
            for shape in [Shape::CLOSED, Shape::OPEN] {
                let clip = Clip::new(shape, scale, width, (6, 4));
                assert_eq!(clip.y, 4 + (8. * scale) as i32);
                assert!((2 * (clip.x - 6) + clip.w - width).abs() <= 1);
                assert!(clip.h >= clip.diameter);
                assert!(clip.w < width);
            }
        }
    }
}
