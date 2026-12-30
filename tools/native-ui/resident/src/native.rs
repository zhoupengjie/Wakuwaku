//! A real popup with no shell registration. CPUI renders off-screen so opening
//! the window never needs the Explorer taskbar that she may be replacing.
use crate::layout::Layout;
use cpui::{Rect, Snapshot};
use std::{
    io,
    ptr::{self, null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                GetCapture, GetFocus, GetKeyState, ReleaseCapture, SetActiveWindow, SetCapture,
                SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_APPS, VK_DOWN, VK_END,
                VK_ESCAPE, VK_F10, VK_HOME, VK_LEFT, VK_LWIN, VK_RETURN, VK_RIGHT, VK_RWIN,
                VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const COMMANDS: u32 = WM_APP + 1;
const REFRESH: u32 = WM_APP + 2;
const CANCEL: u32 = WM_APP + 3;
const BLUR: u32 = WM_APP + 4;
const VERIFY: u32 = WM_APP + 5;
const STYLES: u32 = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST;

pub(crate) enum Message {
    Commands,
    Refresh,
    Verify,
    Pointer(Pointer),
    Key(Key),
    Blur,
    Quit,
}

pub(crate) enum Key {
    Arrow { back: bool },
    Tab { back: bool },
    Boundary { end: bool },
    Activate { menu: bool },
    Escape,
}

pub(crate) enum Pointer {
    Move(f32, f32),
    Press(f32, f32, bool),
    Release(f32, f32),
    Secondary(f32, f32),
    Leave,
    Cancel,
}

// SendMessage can re-enter this callback even during a layout change. It
// never borrows the scene or renderer. Only the outer loop consumes input.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the OS supplied all four parameters for the live window.
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            WM_ERASEBKGND => 1,
            WM_CONTEXTMENU => 0,
            WM_SETCURSOR if lp as u16 as u32 == HTCLIENT => {
                let hand = GetWindowLongW(hwnd, GWLP_USERDATA) != 0;
                SetCursor(LoadCursorW(
                    null_mut(),
                    if hand { IDC_HAND } else { IDC_ARROW },
                ));
                1
            }
            WM_CLOSE | WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => {
                // Queue a check after Windows finishes moving or minimizing her.
                // Her own placements send these too, so never redraw in here.
                let result = DefWindowProcW(hwnd, msg, wp, lp);
                PostMessageW(hwnd, VERIFY, 0, 0);
                result
            }
            WM_KILLFOCUS => {
                PostMessageW(hwnd, BLUR, 0, 0);
                0
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                PostMessageW(hwnd, CANCEL, 0, 0);
                0
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => {
                // The core sends the new physical rectangle and scale together.
                PostMessageW(hwnd, REFRESH, 0, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct Region(HRGN);

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: ownership is handed to Windows only on a successful SetWindowRgn.
        unsafe {
            DeleteObject(self.0);
        }
    }
}

impl Region {
    fn new(area: Rect, scale: f32, radius: f32) -> Option<Self> {
        let px = |v: f32| (v * scale).round() as i32;
        let (l, t, r, b) = (
            px(area.x),
            px(area.y),
            px(area.x + area.w),
            px(area.y + area.h),
        );
        let d = px(radius * 2.);
        // SAFETY: these allocate GDI regions from value parameters only.
        let handle = unsafe {
            if d == 0 {
                CreateRectRgn(l, t, r, b)
            } else {
                CreateRoundRectRgn(l, t, r + 1, b + 1, d, d)
            }
        };
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn outline(layout: Layout) -> Option<Self> {
        let s = layout.scale;
        if let Some(home) = layout.capsule {
            return Self::new(home, s, home.h / 2.);
        }
        let Some(bar) = layout.bar else {
            return Self::new(layout.card?, s, 18.);
        };
        let strip = Self::new(bar, s, 0.)?;
        if let Some(card) = layout.card {
            // The space above the other buttons still belongs to the app behind her.
            let card = Self::new(card, s, 18.)?;
            // SAFETY: both regions are owned here. GDI allows a source as destination.
            if unsafe { CombineRgn(strip.0, strip.0, card.0, RGN_OR) } == RGN_ERROR {
                return None;
            }
        }
        Some(strip)
    }
}

// The DIB and memory DC live for the whole size, including frames where
// only a small label changes. Neither is selected into a screen DC.
pub(crate) struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    size: SIZE,
}

impl Dib {
    pub fn new(layout: Layout) -> io::Result<Self> {
        let (w, h) = (layout.bounds.w, layout.bounds.h);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // first row at the top
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the header describes a positive, bounded, tightly packed
        // image. The bitmap owns its storage and stays selected in this DC.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            let previous = if bitmap.is_null() || raw.is_null() {
                null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            if previous.is_null() || previous as isize == -1 {
                let error = io::Error::last_os_error();
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return Err(error);
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: raw.cast(),
                size: SIZE { cx: w, cy: h },
            })
        }
    }

    fn copy(&mut self, frame: &Snapshot) -> io::Result<()> {
        let size = (self.size.cx as u32, self.size.cy as u32);
        if size != (frame.width, frame.height)
            || frame.pixels.len() != size.0 as usize * size.1 as usize
        {
            return Err(io::Error::other("CPUI frame size mismatch"));
        }
        // SAFETY: both images contain this many premultiplied ARGB pixels.
        // GdiFlush completes any use of the DIB before its next CPU write.
        unsafe {
            GdiFlush();
            ptr::copy_nonoverlapping(frame.pixels.as_ptr(), self.bits, frame.pixels.len());
        }
        Ok(())
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: her DC owns the selection and no drawing is still in flight.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub(crate) struct Native {
    hwnd: HWND,
    tracking: bool,
    previous: Option<(HWND, u32)>,
}

impl Native {
    pub fn new(layout: Layout) -> io::Result<Self> {
        // SAFETY: the main thread stays DPI-aware until exit. The class name,
        // title and callback all have static lifetime. No app pointer escapes.
        unsafe {
            if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
                return Err(io::Error::last_os_error());
            }
            let class = WNDCLASSW {
                // Windows applies the user's own double-click time and distance.
                style: CS_DBLCLKS,
                hInstance: GetModuleHandleW(null()),
                lpfnWndProc: Some(window_proc),
                lpszClassName: w!("WakuResident"),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let r = layout.bounds;
            let hwnd = CreateWindowExW(
                STYLES,
                class.lpszClassName,
                w!("Wakuwaku · CPUI"),
                WS_POPUP,
                r.x,
                r.y,
                r.w,
                r.h,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                hwnd,
                tracking: false,
                previous: None,
            })
        }
    }

    pub fn id(&self) -> isize {
        self.hwnd as isize
    }

    pub fn wake(id: isize) -> bool {
        // SAFETY: no pointer crosses threads. A destroyed window rejects the wake.
        unsafe { PostMessageW(id as HWND, COMMANDS, 0, 0) != 0 }
    }

    pub fn present(
        &mut self,
        layout: Layout,
        dib: &mut Dib,
        image: &Snapshot,
        place: bool,
    ) -> io::Result<()> {
        dib.copy(image)?;
        let dest = POINT {
            x: layout.bounds.x,
            y: layout.bounds.y,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the thread owns the HWND and the fully initialized DIB.
        // Position, size and pixels are submitted in one layered-window call.
        unsafe {
            if place {
                if IsIconic(self.hwnd) != 0 {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                let region = Region::outline(layout).ok_or_else(io::Error::last_os_error)?;
                if SetWindowRgn(self.hwnd, region.0, 0) == 0 {
                    return Err(io::Error::last_os_error());
                }
                std::mem::forget(region);
            }
            if UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &dest,
                &dib.size,
                dib.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if place {
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE;
                if SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) == 0 {
                    return Err(io::Error::last_os_error());
                }
                if !self.settled(layout, true) {
                    return Err(io::Error::other("resident window placement failed"));
                }
            }
        }
        Ok(())
    }

    pub fn settled(&self, layout: Layout, visible: bool) -> bool {
        let mut rect = RECT::default();
        let want = layout.bounds;
        // SAFETY: this thread owns the window. A hidden scene never needs
        // restoring, even if a game moved or minimized her before taking over.
        unsafe {
            if !visible {
                return IsWindowVisible(self.hwnd) == 0;
            }
            IsWindowVisible(self.hwnd) != 0
                && IsIconic(self.hwnd) == 0
                && GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & STYLES == STYLES
                && GetWindowRect(self.hwnd, &mut rect) != 0
                && (
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                ) == (want.x, want.y, want.w, want.h)
        }
    }

    pub fn cursor(&self, hand: bool, over: bool) {
        // SAFETY: USERDATA holds only our boolean. Never change another
        // window's cursor when the pipe wakes us with the pointer elsewhere.
        unsafe {
            if (GetWindowLongW(self.hwnd, GWLP_USERDATA) != 0) != hand {
                SetWindowLongW(self.hwnd, GWLP_USERDATA, i32::from(hand));
                if over {
                    SetCursor(LoadCursorW(
                        null_mut(),
                        if hand { IDC_HAND } else { IDC_ARROW },
                    ));
                }
            }
        }
    }

    fn release(&self) {
        // SAFETY: only her own capture is released.
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
    }

    fn owns_keyboard(&self) -> bool {
        // SAFETY: only the UI thread reads its own focus.
        unsafe { GetForegroundWindow() == self.hwnd && GetFocus() == self.hwnd }
    }

    // Only an explicit grant after Win has been released may activate the
    // popup. Its no-activate style and mouse handling never change.
    pub fn take_keyboard(&mut self) -> bool {
        if self.previous.is_some() {
            return self.owns_keyboard();
        }
        // SAFETY: this thread owns the popup. Windows may deny foreground
        // activation, in which case the keyboard stays with the current app.
        unsafe {
            if IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 {
                return false;
            }
            let old = GetForegroundWindow();
            let mut pid = 0;
            if !old.is_null() && old != self.hwnd {
                GetWindowThreadProcessId(old, &mut pid);
            }
            if old != self.hwnd && SetForegroundWindow(self.hwnd) == 0 {
                // A global Win+T/B hook need not own the foreground grant.
                // Follow her classic keyboard path, but only for a responsive
                // foreground window that still belongs to the same process.
                // Never send a synthetic Alt or wait on an unresponsive app.
                let mine = GetCurrentThreadId();
                let mut owner = 0;
                if pid == 0
                    || GetForegroundWindow() != old
                    || SendMessageTimeoutW(
                        old,
                        WM_NULL,
                        0,
                        0,
                        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                        75,
                        null_mut(),
                    ) == 0
                {
                    return false;
                }
                let other = GetWindowThreadProcessId(old, &mut owner);
                if other == 0
                    || other == mine
                    || owner != pid
                    || GetForegroundWindow() != old
                    || AttachThreadInput(mine, other, 1) == 0
                {
                    return false;
                }
                if GetForegroundWindow() == old {
                    BringWindowToTop(self.hwnd);
                    SetForegroundWindow(self.hwnd);
                }
                AttachThreadInput(mine, other, 0);
                if GetForegroundWindow() != self.hwnd {
                    return false;
                }
            }
            self.previous = Some((old, pid));
            if GetForegroundWindow() == self.hwnd && GetFocus() != self.hwnd {
                SetFocus(self.hwnd);
            }
        }
        self.owns_keyboard()
    }

    pub fn release_keyboard(&mut self) {
        let Some((old, pid)) = self.previous.take() else {
            return;
        };
        // SAFETY: restore the last application only if it is still there
        // and the user hasn't already switched away from this window.
        unsafe {
            if GetForegroundWindow() != self.hwnd {
                return;
            }
            let mut current = 0;
            if pid != 0
                && GetWindowThreadProcessId(old, &mut current) != 0
                && current == pid
                && IsWindowVisible(old) != 0
                && IsIconic(old) == 0
                && SetForegroundWindow(old) != 0
            {
                return;
            }
            SetActiveWindow(null_mut());
        }
    }

    pub fn hide(&mut self) -> io::Result<()> {
        self.release();
        self.tracking = false;
        // SAFETY: visibility can be changed on this window's owning thread.
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
            if IsWindowVisible(self.hwnd) != 0 {
                return Err(io::Error::other("resident window did not hide"));
            }
        }
        Ok(())
    }

    pub fn next(&mut self, scale: f32) -> io::Result<Message> {
        let mut msg = MSG::default();
        // SAFETY: block in this window's own thread queue. Dispatch only
        // the OS messages not already handled as input to the scene.
        unsafe {
            loop {
                match GetMessageW(&mut msg, null_mut(), 0, 0) {
                    -1 => return Err(io::Error::last_os_error()),
                    0 => return Ok(Message::Quit),
                    _ => {}
                }
                if msg.hwnd == self.hwnd {
                    let x = (msg.lParam as i16) as f32 / scale;
                    let y = ((msg.lParam >> 16) as i16) as f32 / scale;
                    match msg.message {
                        COMMANDS => return Ok(Message::Commands),
                        REFRESH => return Ok(Message::Refresh),
                        VERIFY => return Ok(Message::Verify),
                        BLUR if self.previous.is_some() && !self.owns_keyboard() => {
                            // Ignore a delayed notification from a previous activation.
                            self.previous = None;
                            return Ok(Message::Blur);
                        }
                        WM_KEYDOWN | WM_SYSKEYDOWN
                            if self.previous.is_some() && self.owns_keyboard() =>
                        {
                            let vk = msg.wParam as u16;
                            let shift = GetKeyState(i32::from(VK_SHIFT)) < 0;
                            let repeat = msg.lParam & (1 << 30) != 0;
                            if (msg.message == WM_KEYDOWN || (vk == VK_F10 && shift))
                                && GetKeyState(i32::from(VK_LWIN)) >= 0
                                && GetKeyState(i32::from(VK_RWIN)) >= 0
                            {
                                let key = match vk {
                                    VK_LEFT | VK_UP => Key::Arrow { back: true },
                                    VK_RIGHT | VK_DOWN => Key::Arrow { back: false },
                                    VK_TAB => Key::Tab { back: shift },
                                    VK_HOME | VK_END => Key::Boundary { end: vk == VK_END },
                                    VK_RETURN | VK_SPACE if !repeat => {
                                        Key::Activate { menu: false }
                                    }
                                    VK_APPS | VK_F10 if !repeat && (vk == VK_APPS || shift) => {
                                        Key::Activate { menu: true }
                                    }
                                    VK_ESCAPE => Key::Escape,
                                    _ => continue,
                                };
                                return Ok(Message::Key(key));
                            }
                        }
                        CANCEL => {
                            self.release();
                            return Ok(Message::Pointer(Pointer::Cancel));
                        }
                        WM_MOUSEMOVE => {
                            if !self.tracking {
                                let mut tracking = TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_LEAVE,
                                    hwndTrack: self.hwnd,
                                    dwHoverTime: 0,
                                };
                                self.tracking = TrackMouseEvent(&mut tracking) != 0;
                            }
                            return Ok(Message::Pointer(Pointer::Move(x, y)));
                        }
                        WM_MOUSELEAVE => {
                            self.tracking = false;
                            self.release();
                            return Ok(Message::Pointer(Pointer::Leave));
                        }
                        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                            SetCapture(self.hwnd);
                            return Ok(Message::Pointer(Pointer::Press(
                                x,
                                y,
                                msg.message == WM_LBUTTONDBLCLK,
                            )));
                        }
                        WM_LBUTTONUP => {
                            self.release();
                            return Ok(Message::Pointer(Pointer::Release(x, y)));
                        }
                        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => {
                            return Ok(Message::Pointer(Pointer::Secondary(x, y)));
                        }
                        _ => {}
                    }
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        self.release_keyboard();
        // SAFETY: the owner drops this once, on the thread that created it.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
