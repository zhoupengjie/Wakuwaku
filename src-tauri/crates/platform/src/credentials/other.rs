pub fn write_named(_name: &str, _password: &str) -> Result<(), String> {
    Err("not on this system".into())
}
pub fn read_named(_name: &str) -> Option<String> {
    None
}
pub fn delete_named(_name: &str) {}
