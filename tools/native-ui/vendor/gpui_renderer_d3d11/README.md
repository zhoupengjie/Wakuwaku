# gpui_renderer_d3d11 0.3.0 for Wakuwaku

This is the Windows renderer from [GPUI](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_renderer_d3d11),
as published on [crates.io](https://crates.io/crates/gpui_renderer_d3d11/0.3.0).
The archive SHA-256 is
`45d177a9bb51b2ce8ec40209b89bee463d9571e4cb6844546ee8455512e07447`.
It remains under [Apache 2.0](LICENSE-APACHE). Include this license with
distributions of the panel.

Only the native preview workspace patches this crate. It uses the published
manifest with publishing disabled and the enclosing workspace's lockfile.
The build script, atlas and shaders are unchanged.

## Wakuwaku changes

- `src/directx_devices.rs` honors `WAKU_PANEL_ADAPTER` on startup and recovery.
  The parent sets it only on her panel process. It contains a decimal DXGI
  adapter LUID with a signed 32-bit high part and unsigned 32-bit low part
  separated by a colon. An invalid value, missing adapter or failed device
  creation fails an explicit request. Without a target she first asks
  `IDXGIFactory6` for minimum-power ordering. Standard DXGI enumeration
  remains available on older systems or when the preference yields no
  usable device, including on software-rendered virtual desktops.
- `src/handoff.rs` checks the LUID returned by the created DXGI device.
  `active_adapter()` returns this actual LUID once the current device has
  submitted a frame. The first successful submission pins the LUID for
  recovery in this panel process. A different GPU needs a new panel.
- `src/gpui_renderer_d3d11.rs` exposes both observations and disables
  DirectComposition for a layered panel. The renderer and session clear
  the active LUID on failed drawing or submission, resize failure or
  detected device loss. A late error or frame from an old renderer cannot
  clear or certify its replacement. A drawing or submission error stays
  visible to the host through the panel's next heartbeat.
- `src/directx_renderer.rs` chooses the output surface and counts completed
  submissions. `present_count()` is cumulative across device recoveries.
  Compare it with a baseline before painting. A count alone cannot establish
  which state she painted or whether the user can see her.

## Optional layered panel

Only `WAKU_PANEL_SURFACE=layered` in the panel process selects this path.
Without it GPUI keeps its original swap chain and composition choices,
counting only `Present` calls that return `S_OK`.

With it `src/layered.rs` creates an offscreen BGRA target on her selected
D3D11 device. The usual GPUI shaders and atlas draw the scene. This path
creates no swap chain and never calls `Present`. The same device, dimensions
and pixel format back the readback texture. A GPUI repaint maps this texture,
copies its premultiplied rows into a top-down DIB and submits the bitmap via
[UpdateLayeredWindow](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-updatelayeredwindow).
A transparent center on this filled panel indicates an empty frame, which
is skipped. Only successful submissions at the verified physical size count.
There is no background readback timer.
The memory DC, DIB and textures are reused until a resize or device change.
Readback still synchronizes with the driver, so the host retains the panel
timeout and fallback.

The panel owns window style, clipping and placement. It creates a borderless
`WS_POPUP` with `WS_EX_LAYERED`, without `WS_EX_NOREDIRECTIONBITMAP`. When the
physical client rectangle, frame and texture differ during a DPI change,
the renderer waits for a matching draw. Bitmap submission never changes
the position or size of the window.
