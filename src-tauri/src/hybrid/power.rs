//! Power callbacks enqueue a wakeup only. Query a fresh, coherent sample on
//! the host's controller thread, including after suspend or a missed event.
use std::{ffi::c_void, ptr};
use waku_desktop::hybrid::Supply;
use windows_sys::Win32::{
    System::{
        Power::{
            GetSystemPowerStatus, PowerSettingRegisterNotification,
            PowerSettingUnregisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY,
            SYSTEM_POWER_STATUS,
        },
        SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_POWER_SAVING_STATUS},
    },
    UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK,
};

pub(super) fn read() -> Supply {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the operating system fills an initialized status record.
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return Supply::default();
    }
    let known = status.BatteryFlag != 255;
    let installed = !known || status.BatteryFlag & 128 == 0;
    Supply {
        plugged: match status.ACLineStatus {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        percent: (installed && status.BatteryLifePercent <= 100)
            .then_some(status.BatteryLifePercent),
        saver: status.SystemStatusFlag & 1 != 0,
        critical: installed && known && status.BatteryFlag & 4 != 0,
        charging: installed && known && status.BatteryFlag & 8 != 0,
    }
}

unsafe extern "system" fn changed(_: *const c_void, _: u32, _: *const c_void) -> u32 {
    super::supply_changed();
    0
}

pub(super) struct Subscription {
    handles: Vec<HPOWERNOTIFY>,
    _params: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
}

impl Subscription {
    pub fn watch() -> Self {
        let mut params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(changed),
            Context: ptr::null_mut(),
        });
        let mut handles = Vec::new();
        for id in [GUID_ACDC_POWER_SOURCE, GUID_POWER_SAVING_STATUS] {
            let mut handle = ptr::null_mut();
            // SAFETY: Windows receives a stable callback with no borrowed
            // state. The subscription keeps the parameters until unregister.
            if unsafe {
                PowerSettingRegisterNotification(
                    &id,
                    DEVICE_NOTIFY_CALLBACK,
                    (&mut *params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                    &mut handle,
                )
            } == 0
            {
                handles.push(handle as HPOWERNOTIFY);
            }
        }
        Self {
            handles,
            _params: params,
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        for handle in self.handles.drain(..) {
            // SAFETY: exactly the successful registrations above.
            unsafe {
                PowerSettingUnregisterNotification(handle);
            }
        }
    }
}
