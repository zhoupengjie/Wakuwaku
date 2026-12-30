//! Her GPUI popup owns no taskbar, monitor policy, global hook or window below it.
use gpui::{
    Bounds, DisplayId, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, io, ptr};
use waku_ui_client::{Rect, State};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        ClientToScreen, CreateRectRgn, CreateRoundRectRgn, DeleteObject, MONITOR_DEFAULTTONEAREST,
        MonitorFromPoint, RDW_INTERNALPAINT, RDW_INVALIDATE, RDW_NOERASE, RDW_UPDATENOW,
        RedrawWindow, SetWindowRgn,
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetForegroundWindow, GetWindowLongPtrW,
            GetWindowRect, MA_NOACTIVATE, PostMessageW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
            SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_APP, WM_ERASEBKGND, WM_MOUSEACTIVATE,
            WM_NCDESTROY, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_STATICEDGE,
            WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        },
    },
};

pub const CORNER: f32 = 20.;

fn layered() -> bool {
    std::env::var_os("WAKU_PANEL_SURFACE").is_some_and(|v| v == "layered")
}

// There is one popup on this UI thread. Post only once per batch of input
// or model changes. Pumping WM_PAINT inside cx.notify() would re-enter GPUI
// while it still holds the window and lose the newly requested frame.
const PAINT_PANEL: u32 = WM_APP + 0x25a;
thread_local! {
    static QUEUED: Cell<bool> = const { Cell::new(false) };
}

fn queue_frame(hwnd: HWND) {
    // SAFETY: an asynchronous message with no payload for her own live HWND.
    if !QUEUED.replace(true) && unsafe { PostMessageW(hwnd, PAINT_PANEL, 0, 0) } == 0 {
        QUEUED.set(false);
    }
}

pub fn options(state: &State) -> WindowOptions {
    let r = state.rect;
    let logical = |n: i32| px(n as f32 / state.scale);
    let center = POINT {
        x: r.x + r.w / 2,
        y: r.y + r.h / 2,
    };
    // SAFETY: MonitorFromPoint borrows no memory. GPUI's Windows display ID
    // is the HMONITOR, even on a display left of the primary at another DPI.
    let display = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(logical(r.x), logical(r.y)),
            size: size(logical(r.w), logical(r.h)),
        })),
        display_id: Some(DisplayId::new(display as u64)),
        kind: WindowKind::PopUp,
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        show: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    if layered() {
        // Her animation timer already implements the host's dynamic budget.
        // A delayed display link may never retry an inactive-window frame.
        // Leave GPUI's low-power and thermal limits in place.
        options.inactive_frame_interval = None;
    }
    options
}

// GPUI 0.3's Windows event loop otherwise answers MA_ACTIVATE even for
// WS_EX_NOACTIVATE popups. Change only clicks on her own window.
unsafe extern "system" fn keep_focus(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    is_layered: usize,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return MA_NOACTIVATE as LRESULT;
    }
    if is_layered != 0 {
        match msg {
            PAINT_PANEL => {
                QUEUED.set(false);
                // SAFETY: a private message runs outside her GPUI update.
                // Internal paints work even with the empty staging region.
                unsafe {
                    RedrawWindow(
                        hwnd,
                        ptr::null(),
                        ptr::null_mut(),
                        RDW_UPDATENOW | RDW_INTERNALPAINT | RDW_INVALIDATE | RDW_NOERASE,
                    );
                }
                return 0;
            }
            WM_ERASEBKGND => return 1,
            _ => {}
        }
    }
    // SAFETY: comctl32 calls us on the owning thread with this live HWND.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(keep_focus), id);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub struct Native {
    pub handle: isize,
    layered: bool,
    offset: (i32, i32),
    clip: Option<(Rect, i32)>,
}

impl Native {
    pub fn open(window: &Window, target: Rect) -> io::Result<Self> {
        let raw =
            HasWindowHandle::window_handle(window).map_err(|e| io::Error::other(e.to_string()))?;
        let RawWindowHandle::Win32(raw) = raw.as_raw() else {
            return Err(io::Error::other("Expected a Win32 panel"));
        };
        let handle = raw.hwnd.get();
        let hwnd = handle as HWND;
        let mut native = Self {
            handle,
            layered: layered(),
            offset: (0, 0),
            clip: None,
        };
        // SAFETY: this is her own live window, before she first shows it.
        // No pointers to Rust state are kept by the window procedure.
        unsafe {
            let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 | WS_EX_NOACTIVATE;
            if native.layered {
                // UpdateLayeredWindow consumes a whole window-sized BGRA bitmap.
                // The client and outer bounds must be identical at every DPI.
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                let frame = WS_CAPTION
                    | WS_THICKFRAME
                    | WS_CHILD
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX;
                SetWindowLongPtrW(hwnd, GWL_STYLE, ((style & !frame) | WS_POPUP) as isize);
                ex &= !(WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_WINDOWEDGE
                    | WS_EX_CLIENTEDGE
                    | WS_EX_DLGMODALFRAME
                    | WS_EX_STATICEDGE);
                ex |= WS_EX_LAYERED;
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
            let applied = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if native.layered
                && (applied & (WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP) != WS_EX_LAYERED
                    || SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
                    ) == 0)
            {
                return Err(io::Error::other("Could not prepare a layered panel"));
            }
            if applied & WS_EX_NOACTIVATE == 0
                || SetWindowSubclass(hwnd, Some(keep_focus), 1, native.layered as usize) == 0
            {
                return Err(io::Error::other("Could not prevent activation"));
            }
        }
        native.place(target)?;
        // An empty native region consumes no clicks and shows no pixels.
        // A hidden or DWM-cloaked window would suspend GPUI's warm-up frames.
        native.crop(Rect::default(), 0)?;
        // SAFETY: never bring the candidate to the foreground.
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        Ok(native)
    }

    pub fn place(&mut self, target: Rect) -> io::Result<()> {
        let hwnd = self.handle as HWND;
        // Her measured resize frame can change during a WM_DPICHANGED.
        for _ in 0..3 {
            let mut frame = RECT::default();
            let mut client = RECT::default();
            let mut origin = POINT::default();
            // SAFETY: GPUI owns the HWND throughout this window update.
            // Each query writes to a separate, live stack value.
            unsafe {
                if GetWindowRect(hwnd, &mut frame) == 0
                    || GetClientRect(hwnd, &mut client) == 0
                    || ClientToScreen(hwnd, &mut origin) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                self.offset = (origin.x - frame.left, origin.y - frame.top);
                let dx = target.x - origin.x;
                let dy = target.y - origin.y;
                let dw = target.w - client.right;
                let dh = target.h - client.bottom;
                if (dx, dy, dw, dh) == (0, 0, 0, 0) {
                    if self.layered
                        && (self.offset != (0, 0)
                            || frame.right - frame.left != target.w
                            || frame.bottom - frame.top != target.h)
                    {
                        return Err(io::Error::other("Unexpected border on a layered panel"));
                    }
                    return Ok(());
                }
                if SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    frame.left + dx,
                    frame.top + dy,
                    frame.right - frame.left + dw,
                    frame.bottom - frame.top + dh,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        Err(io::Error::other(
            "Could not place her panel on the requested monitor",
        ))
    }

    pub fn reveal(&mut self, state: &State, progress: f32) -> io::Result<()> {
        if !state.visible || progress <= 0. {
            return self.crop(Rect::default(), 0);
        }
        let Rect { w, h, .. } = state.rect;
        let height = ((0.62 + progress * 0.38) * h as f32).round() as i32;
        let (x, top) = self.offset;
        let y = top + if state.bottom { h - height } else { 0 };
        self.crop(
            Rect { x, y, w, h: height },
            (CORNER * 2. * state.scale).round() as i32,
        )
    }

    fn crop(&mut self, r: Rect, diameter: i32) -> io::Result<()> {
        if self.clip == Some((r, diameter)) {
            return Ok(());
        }
        // SAFETY: a successful SetWindowRgn transfers the region to Windows;
        // on failure it is still hers to delete. It clips painting and input.
        unsafe {
            let region = if diameter == 0 {
                CreateRectRgn(0, 0, 0, 0)
            } else {
                CreateRoundRectRgn(r.x, r.y, r.x + r.w + 1, r.y + r.h + 1, diameter, diameter)
            };
            if region.is_null() {
                return Err(io::Error::other("Could not create her panel region"));
            }
            if SetWindowRgn(self.handle as HWND, region, 1) == 0 {
                DeleteObject(region);
                return Err(io::Error::other("Could not apply her panel region"));
            }
        }
        self.clip = Some((r, diameter));
        Ok(())
    }

    pub fn request_frame(&self) {
        if self.layered {
            queue_frame(self.handle as HWND);
        }
    }

    pub fn warm_up(&self) {
        if self.layered {
            return;
        }
        // An empty hit region has no invalid client pixels. Ask for an
        // internal paint so GPUI can still present the staged scene.
        // SAFETY: request a deferred paint on this popup's own UI thread.
        unsafe {
            RedrawWindow(
                self.handle as HWND,
                ptr::null(),
                ptr::null_mut(),
                RDW_INTERNALPAINT,
            )
        };
    }

    pub fn keyboard(&self) -> bool {
        // SAFETY: called only for an explicit click on the keyboard control.
        let hwnd = self.handle as HWND;
        unsafe { GetForegroundWindow() == hwnd || SetForegroundWindow(hwnd) != 0 }
    }
}
