use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

const ACCOUNT: &str = "wakuwaku";

// One by its whole name there (LibreHardwareMonitor's, lhm.rs).
pub fn write_named(name: &str, password: &str) -> Result<(), String> {
    set_generic_password(name, ACCOUNT, password.as_bytes()).map_err(|e| e.to_string())
}

pub fn read_named(name: &str) -> Option<String> {
    let bytes = get_generic_password(name, ACCOUNT).ok()?;
    String::from_utf8(bytes).ok()
}

pub fn delete_named(name: &str) {
    let _ = delete_generic_password(name, ACCOUNT);
}
