use super::Chain;

pub fn chain_of(_pid: u32) -> Chain {
    Vec::new()
}
pub fn hook_chain(_host: Option<&str>) -> Chain {
    Vec::new()
}
pub fn parent_names(_max: usize) -> Vec<String> {
    Vec::new()
}
pub fn outermost_of(pid: u32, _app: &str) -> u32 {
    pid
}
pub fn client_of(_client_port: u16, _server_port: u16) -> Option<u32> {
    None
}
pub fn front_chain(_server: u32, _hints: &[&str]) -> Chain {
    Vec::new()
}
pub fn is_listening(_port: u16) -> bool {
    true
}
pub fn window_of(_chain: &Chain, _hints: &[&str], _needs_own: bool) -> Option<isize> {
    None
}
pub fn wake(_chain: &Chain, _hints: &[&str]) -> Option<isize> {
    None
}
pub fn windows_for(asks: &[(Chain, Vec<String>)]) -> Vec<Option<(isize, u32)>> {
    asks.iter().map(|_| None).collect()
}
pub fn still_there(_hwnd: isize, _pid: u32) -> bool {
    false
}
pub fn started_ms(_pid: u32) -> Option<u64> {
    None
}
pub fn started_named(_exe: &str) -> Vec<u64> {
    Vec::new()
}
pub fn still_running(_pid: u32, _at: u64) -> bool {
    false
}
pub fn bring(_hwnd: isize) -> bool {
    false
}
pub fn desktop_session(_cli_session: &str) -> Option<String> {
    None
}
pub fn open_url(_url: &str) -> bool {
    false
}
pub fn cmdline_of(_pid: u32) -> Option<String> {
    None
}
pub fn agy_cli_info() -> Option<(u32, String)> {
    None
}
