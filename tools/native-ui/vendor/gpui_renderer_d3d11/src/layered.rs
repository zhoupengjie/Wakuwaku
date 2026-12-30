//! Wakuwaku's optional Windows panel surface. GPUI still draws the scene on
//! the chosen D3D11 adapter. Only the way her premultiplied BGRA frame gets
//! from that adapter to the HWND changes.

use std::{ffi::c_void, ptr, sync::OnceLock};

use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT, RECT, SIZE},
    Graphics::{
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
            D3D11_MAPPED_SUBRESOURCE, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext,
            ID3D11Texture2D,
        },
        Dxgi::Common::DXGI_SAMPLE_DESC,
        Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
            DeleteObject, GdiFlush, HBITMAP, HDC, HGDIOBJ, SelectObject,
        },
    },
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, ULW_ALPHA,
        UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
    },
};

/// Fixed for the life of the panel process, including device recovery.
pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("WAKU_PANEL_SURFACE").is_some_and(|s| s == "layered"))
}

/// All allocations belong to one drawable size on one device. Both textures,
/// the memory DC and the top-down DIB are reused between repaints.
pub(super) struct Layered {
    pub target: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    size: (i32, i32),
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut c_void,
}

impl Layered {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        let valid = 1..=D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;
        ensure!(
            valid.contains(&width) && valid.contains(&height),
            "Invalid panel texture size"
        );
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: crate::directx_renderer::RENDER_TARGET_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let texture = |desc: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
            let mut result = None;
            // SAFETY: descriptors and the returned COM pointer live through the call.
            unsafe { device.CreateTexture2D(desc, None, Some(&mut result))? };
            result.context("Missing panel texture")
        };
        let target = texture(&desc)?;
        let staging = texture(&D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc
        })?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: her UI thread owns these handles throughout. Drop releases
        // partially initialized resources if a subsequent allocation fails.
        unsafe {
            let dc = CreateCompatibleDC(None);
            ensure!(!dc.is_invalid(), "Creating panel memory DC");
            let mut surface = Self {
                target,
                staging,
                size: (width as i32, height as i32),
                dc,
                bitmap: HBITMAP::default(),
                previous: HGDIOBJ::default(),
                pixels: ptr::null_mut(),
            };
            surface.bitmap = CreateDIBSection(
                Some(dc),
                &info,
                DIB_RGB_COLORS,
                &mut surface.pixels,
                None,
                0,
            )?;
            ensure!(!surface.pixels.is_null(), "Missing panel DIB storage");
            surface.previous = SelectObject(dc, surface.bitmap.into());
            ensure!(!surface.previous.is_invalid(), "Selecting panel bitmap");
            Ok(surface)
        }
    }

    fn fits(&self, hwnd: HWND) -> Result<bool> {
        // The panel sets the styles and places its client area. A GPUI draw
        // before that, or during a DPI transition, cannot confirm readiness.
        let mut frame = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: all out-parameters are local and the HWND belongs to this renderer.
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_LAYERED.0 | WS_EX_NOREDIRECTIONBITMAP.0) != WS_EX_LAYERED.0
                || GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_POPUP.0 == 0
            {
                return Ok(false);
            }
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut frame)?;
            ClientToScreen(hwnd, &mut origin).ok()?;
        }
        Ok((client.right, client.bottom) == self.size
            && (frame.right - frame.left, frame.bottom - frame.top) == self.size
            && (origin.x, origin.y) == (frame.left, frame.top))
    }

    pub fn submit(&mut self, hwnd: HWND, context: &ID3D11DeviceContext) -> Result<bool> {
        if !self.fits(hwnd)? {
            return Ok(false);
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let row = self.size.0 as usize * 4;
        let rows = self.size.1 as usize;
        // SAFETY: both textures have identical dimensions and BGRA format.
        // Map synchronizes the GPU copy. The DIB has exactly rows * row
        // writable bytes. The mapped source can have padding after each row.
        unsafe {
            context.CopyResource(&self.staging, &self.target);
            let _ = GdiFlush();
            context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let valid = !mapped.pData.is_null() && pitch >= row;
            if valid {
                let source = mapped.pData.cast::<u8>();
                let destination = self.pixels.cast::<u8>();
                if pitch == row {
                    ptr::copy_nonoverlapping(source, destination, row * rows);
                } else {
                    for y in 0..rows {
                        ptr::copy_nonoverlapping(
                            source.add(y * pitch),
                            destination.add(y * row),
                            row,
                        );
                    }
                }
            }
            context.Unmap(&self.staging, 0);
            ensure!(valid, "Invalid panel staging texture");
            // This surface is a single filled panel. GPUI can also submit a
            // transparent frame while constructing the view. It must never
            // replace a visible panel or count toward the ready handshake.
            let center_alpha = row * (rows / 2) + 4 * (self.size.0 as usize / 2) + 3;
            if *self.pixels.cast::<u8>().add(center_alpha) == 0 {
                return Ok(false);
            }
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: fits() verified this exact size and the client origin.
        // The panel retains control of its position and the native clip.
        let size = SIZE {
            cx: self.size.0,
            cy: self.size.1,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                None,
                Some(&size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF::default(),
                Some(&blend),
                ULW_ALPHA,
            )?;
            let _ = GdiFlush();
        }
        Ok(true)
    }
}

impl Drop for Layered {
    fn drop(&mut self) {
        // SAFETY: restore the original bitmap before releasing the memory DC.
        // The previously selected stock bitmap never belongs to us.
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.dc, self.previous);
            }
            let _ = DeleteDC(self.dc);
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}
