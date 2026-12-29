//! Package identity for new and existing desktop windows.
use crate::win32::{CloseHandle, CoInitializeEx, Handle, OpenProcess};

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

thread_local! {
    // COM on the thread that asks the shell (the buttons'), from its first
    // question for as long as it runs.
    static COM: i32 = unsafe { CoInitializeEx(std::ptr::null_mut(), 0x2) };
}

pub fn with_com() {
    COM.with(|_| ());
}

#[link(name = "kernel32")]
extern "system" {
    fn GetApplicationUserModelId(process: Handle, length: *mut u32, id: *mut u16) -> i32;
}

// A packaged program's app, as its package names it.
pub fn process_app_id(pid: u32) -> Option<String> {
    // SAFETY: a handle we close; the id goes into our own buffer of the
    // length passed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return None;
        }
        let mut id = [0u16; 256];
        let mut len = id.len() as u32;
        let done = GetApplicationUserModelId(process, &mut len, id.as_mut_ptr());
        CloseHandle(process);
        // Its length counts the closing 0.
        (done == 0 && len > 1 && len as usize <= id.len()).then(|| String::from_utf16_lossy(&id[..len as usize - 1]))
    }
}
