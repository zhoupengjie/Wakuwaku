//! Wakuwaku additions for a single graphics session in each panel process.
//! The resident UI and the previous panel stay up until she can verify
//! both the new device and a successfully presented frame.

use std::env::{self, VarError};

use anyhow::{Context, Result, ensure};
use parking_lot::Mutex;
use windows::{
    Win32::{
        Foundation::LUID,
        Graphics::{Direct3D11::ID3D11Device, Dxgi::IDXGIDevice},
    },
    core::Interface,
};

struct Active {
    // Opaque identity for comparisons only. No COM reference is kept alive.
    device_id: usize,
    adapter: LUID,
    painted: bool,
}

// The monitor can recreate devices on the frame thread while the window
// finishes an old draw. Never credit the new device with that old frame.
struct Session {
    active: Option<Active>,
    pinned: Option<LUID>,
    presents: u64,
    failed: bool,
}

static SESSION: Mutex<Session> = Mutex::new(Session {
    active: None,
    pinned: None,
    presents: 0,
    failed: false,
});

/// The current device must have submitted a frame of its own.
pub fn active_adapter() -> Option<(i32, u32)> {
    SESSION
        .lock()
        .active
        .as_ref()
        .filter(|active| active.painted)
        .map(|active| (active.adapter.HighPart, active.adapter.LowPart))
}

/// Successful DXGI or layered window submissions, including before device recovery.
pub fn present_count() -> u64 {
    SESSION.lock().presents
}

pub(crate) fn presented(device: &ID3D11Device) {
    let mut session = SESSION.lock();
    if let Some(active) = &mut session.active
        && active.device_id == device.as_raw() as usize
    {
        active.painted = true;
        let adapter = active.adapter;
        session.pinned.get_or_insert(adapter);
        session.presents += 1;
    }
}

pub(crate) fn requested_adapter() -> Result<Option<LUID>> {
    let value = match env::var("WAKU_PANEL_ADAPTER") {
        Ok(value) => value,
        // After her first frame even a previously unknown route is fixed.
        // Only the host can move the panel to a new card, in a new process.
        Err(VarError::NotPresent) => return Ok(SESSION.lock().pinned),
        Err(err) => return Err(err).context("Reading WAKU_PANEL_ADAPTER"),
    };
    let (high, low) = value
        .split_once(':')
        .context("WAKU_PANEL_ADAPTER requires high:low in decimal")?;
    Ok(Some(LUID {
        HighPart: high.parse().context("Invalid adapter HighPart")?,
        LowPart: low.parse().context("Invalid adapter LowPart")?,
    }))
}

pub(crate) fn register(device: &ID3D11Device, requested: Option<LUID>) -> Result<()> {
    let dxgi: IDXGIDevice = device.cast().context("Querying the panel's DXGI device")?;
    let actual = unsafe { dxgi.GetAdapter()?.GetDesc()? }.AdapterLuid;
    ensure!(
        requested.is_none_or(|wanted| wanted == actual),
        "The panel's actual and requested adapters differ"
    );
    let mut session = SESSION.lock();
    ensure!(
        session.pinned.is_none_or(|pinned| pinned == actual),
        "The recovered panel device changed adapters"
    );
    if session.failed {
        // Keep a draw failure visible to her next heartbeat, even if the
        // platform races to install a replacement device in this process.
        return Ok(());
    }
    session.active = Some(Active {
        device_id: device.as_raw() as usize,
        adapter: actual,
        painted: false,
    });
    Ok(())
}

pub(crate) fn forget(device: &ID3D11Device) {
    invalidate(device, false);
}

pub(crate) fn draw_failed(device: &ID3D11Device) {
    invalidate(device, true);
}

fn invalidate(device: &ID3D11Device, failed: bool) {
    // A late error from the old renderer must not clear a recovered device.
    let mut session = SESSION.lock();
    if session
        .active
        .as_ref()
        .is_some_and(|entry| entry.device_id == device.as_raw() as usize)
    {
        session.active = None;
        session.failed |= failed;
    }
}
