#[repr(C)]
pub struct Credential {
    flags: u32,
    kind: u32,
    target: *const u16,
    comment: *const u16,
    last_written: [u32; 2],
    blob_size: u32,
    blob: *const u8,
    persist: u32,
    attribute_count: u32,
    attributes: *const u8,
    target_alias: *const u16,
    user_name: *const u16,
}

#[link(name = "advapi32")]
extern "system" {
    fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
    fn CredReadW(target: *const u16, kind: u32, flags: u32, credential: *mut *mut Credential) -> i32;
    fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
    fn CredFree(buffer: *mut Credential);
}
const GENERIC: u32 = 1;
const PERSIST_LOCAL_MACHINE: u32 = 2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// One by its whole name there (LibreHardwareMonitor's, lhm.rs).
pub fn write_named(name: &str, password: &str) -> Result<(), String> {
    let (target, user) = (wide(name), wide("wakuwaku"));
    let blob = password.as_bytes();
    let credential = Credential {
        flags: 0,
        kind: GENERIC,
        target: target.as_ptr(),
        comment: std::ptr::null(),
        last_written: [0, 0],
        blob_size: blob.len() as u32,
        blob: blob.as_ptr(),
        persist: PERSIST_LOCAL_MACHINE,
        attribute_count: 0,
        attributes: std::ptr::null(),
        target_alias: std::ptr::null(),
        user_name: user.as_ptr(),
    };
    // SAFETY: every pointer is to a buffer alive for the call.
    if unsafe { CredWriteW(&credential, 0) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}

pub fn read_named(name: &str) -> Option<String> {
    let target = wide(name);
    let mut found: *mut Credential = std::ptr::null_mut();
    // SAFETY: the credential Windows gives is read while it is its, then freed.
    unsafe {
        if CredReadW(target.as_ptr(), GENERIC, 0, &mut found) == 0 || found.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts((*found).blob, (*found).blob_size as usize).to_vec();
        CredFree(found);
        String::from_utf8(bytes).ok()
    }
}

pub fn delete_named(name: &str) {
    let target = wide(name);
    // SAFETY: a name ending in 0.
    unsafe { CredDeleteW(target.as_ptr(), GENERIC, 0) };
}

#[cfg(test)]
pub fn credential_size() -> usize {
    std::mem::size_of::<Credential>()
}
