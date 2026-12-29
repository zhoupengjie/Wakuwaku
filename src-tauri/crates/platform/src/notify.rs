// System notifications. Windows shows a toast only for an app it knows, so
// the first time this registers her id (HKCU\Software\Classes\AppUserModelId),
// with a name and an icon: nothing to install. A Mac asks once for
// permission through UserNotifications, and shows her banners once the
// person says yes; an app bundle is needed for that (cargo run's loose
// binary has no bundle id, so it stays quiet).
use std::path::Path;

pub const APP_ID: &str = "com.zhoupengjie.wakuwaku";

#[cfg(windows)]
pub fn register(dir: &Path) {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let icon = dir.join("icon.png");
    if !icon.exists() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&icon, include_bytes!("../../../icons/icon.png"));
    }
    if let Ok((key, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}")) {
        let _ = key.set_value("DisplayName", &"Wakuwaku");
        let _ = key.set_value("IconUri", &icon.to_string_lossy().into_owned());
    }
}

#[cfg(windows)]
pub fn show(body: &str) -> Result<(), String> {
    tauri_winrt_notification::Toast::new(APP_ID)
        .title("Wakuwaku")
        .text1(body)
        .sound(None)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
pub fn register(_dir: &Path) {
    imp::request_permission();
}

#[cfg(target_os = "macos")]
pub fn show(body: &str) -> Result<(), String> {
    imp::show(body)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn register(_dir: &Path) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn show(_body: &str) -> Result<(), String> {
    Err("not on this system".into())
}

#[cfg(target_os = "macos")]
mod imp {
    use std::sync::atomic::{AtomicU64, Ordering};

    use block2::RcBlock;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    #[link(name = "UserNotifications", kind = "framework")]
    extern "C" {}

    // A loose binary (no .app) has no bundle id, and UserNotifications
    // refuses to work without one; stay quiet rather than crash.
    fn bundled() -> bool {
        unsafe {
            let bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
            if bundle.is_null() {
                return false;
            }
            let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
            !id.is_null()
        }
    }

    // Asked once at startup; macOS remembers the answer. Alert | Sound | Badge.
    pub fn request_permission() {
        if !bundled() {
            return;
        }
        unsafe {
            let center: *mut AnyObject = msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
            if center.is_null() {
                return;
            }
            let options: usize = 1 | 2 | 4;
            let done = RcBlock::new(|_granted: Bool, _error: *mut AnyObject| {});
            let _: () = msg_send![center, requestAuthorizationWithOptions: options, completionHandler: &*done];
        }
    }

    pub fn show(body: &str) -> Result<(), String> {
        if !bundled() {
            return Err("no app bundle".into());
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        unsafe {
            let center: *mut AnyObject = msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
            if center.is_null() {
                return Err("no notification center".into());
            }
            let content: *mut AnyObject = msg_send![class!(UNMutableNotificationContent), new];
            if content.is_null() {
                return Err("no notification content".into());
            }
            let title = NSString::from_str("Wakuwaku");
            let text = NSString::from_str(body);
            let _: () = msg_send![content, setTitle: &*title];
            let _: () = msg_send![content, setBody: &*text];
            let ident = NSString::from_str(&format!("wakuwaku-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
            let request: *mut AnyObject = msg_send![class!(UNNotificationRequest), requestWithIdentifier: &*ident, content: content, trigger: std::ptr::null_mut::<AnyObject>()];
            if request.is_null() {
                return Err("no notification request".into());
            }
            let done = RcBlock::new(|_error: *mut AnyObject| {});
            let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: &*done];
        }
        Ok(())
    }
}
