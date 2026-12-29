use crate::lock::Lock;
use std::collections::HashMap;
use std::ffi::c_void;

use super::Chain;

// Where a chain stops: what every program runs under on a Mac.
const ROOTS: [&str; 2] = ["launchd", "init"];
// What a hook command runs in (Codex's and the like).
const SHELLS: [&str; 8] = ["sh", "zsh", "bash", "fish", "dash", "csh", "tcsh", "login"];
const MAX_CHAIN: usize = 16;

// The hints last asked of a window: kept for bring, which gets only the
// handle (the app's pid).
static WANT: Lock<Option<(isize, Vec<String>)>> = Lock::new("jump::WANT", None);

fn norm(name: &str) -> String {
    name.trim_end_matches(".exe").to_lowercase()
}

fn same(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

fn cstr(bytes: &[libc::c_char]) -> String {
    let raw: Vec<u8> = bytes.iter().map(|&c| c as u8).collect();
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

fn bsd(pid: u32) -> Option<libc::proc_bsdinfo> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: our own buffer, its size told.
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr() as *mut c_void, std::mem::size_of::<libc::proc_bsdinfo>() as i32) };
    (n as usize == std::mem::size_of::<libc::proc_bsdinfo>()).then(|| unsafe { info.assume_init() })
}

fn name_of(pid: u32, info: &libc::proc_bsdinfo) -> String {
    let named = cstr(&info.pbi_name);
    if !named.is_empty() {
        return named;
    }
    let comm = cstr(&info.pbi_comm);
    if !comm.is_empty() {
        return comm;
    }
    let mut buf = [0u8; 4096];
    // SAFETY: our own buffer and its length.
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    if n > 0 {
        let path = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
        return path.rsplit('/').next().unwrap_or("").to_string();
    }
    String::new()
}

// Every process: pid → (parent, name).
fn processes() -> HashMap<u32, (u32, String)> {
    // SAFETY: a size query first, then a buffer of that size.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n <= 0 {
        return HashMap::new();
    }
    let mut pids = vec![0 as libc::pid_t; n as usize + 64];
    // SAFETY: our own buffer, its length in bytes.
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr() as *mut c_void, (pids.len() * std::mem::size_of::<libc::pid_t>()) as i32) };
    if got <= 0 {
        return HashMap::new();
    }
    // proc_listallpids answers the number of pids (some versions the
    // bytes): whichever, stay inside the buffer and skip zeros.
    let count = (got as usize).min(pids.len());
    let mut out = HashMap::new();
    for &pid in &pids[..count] {
        if pid <= 0 {
            continue;
        }
        if let Some(info) = bsd(pid as u32) {
            out.insert(pid as u32, (info.pbi_ppid, name_of(pid as u32, &info)));
        }
    }
    out
}

// When a process started, in ms since 1970; None when gone or not ours.
fn started(pid: u32) -> Option<u64> {
    let info = bsd(pid)?;
    Some(info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000)
}

fn named_chain(pid: u32, all: &HashMap<u32, (u32, String)>) -> Vec<(u32, u64, String)> {
    let mut chain: Vec<(u32, u64, String)> = Vec::new();
    let mut cur = pid;
    while chain.len() < MAX_CHAIN {
        let Some((parent, name)) = all.get(&cur) else { break };
        if ROOTS.contains(&norm(name).as_str()) {
            break;
        }
        let Some(at) = started(cur) else { break };
        if chain.last().is_some_and(|&(_, child, _)| at > child) {
            break;
        }
        chain.push((cur, at, name.clone()));
        if *parent == 0 || *parent == cur {
            break;
        }
        cur = *parent;
    }
    chain
}

// A process and the ones above it, up to what every program runs under.
pub fn chain_of(pid: u32) -> Chain {
    named_chain(pid, &processes()).into_iter().map(|(pid, at, _)| (pid, at)).collect()
}

// The chain of a hook command: from its agent up, past the command and
// the shell it runs in.
pub fn hook_chain(host: Option<&str>) -> Chain {
    let named = named_chain(std::process::id(), &processes());
    let host = host.filter(|h| named.iter().skip(1).any(|(_, _, name)| same(name, h)));
    named
        .into_iter()
        .skip(1)
        .skip_while(|(_, _, name)| match host {
            Some(h) => !same(name, h),
            None => SHELLS.contains(&norm(name).as_str()),
        })
        .map(|(pid, at, _)| (pid, at))
        .collect()
}

// The names of the processes above this one, the nearest first.
pub fn parent_names(max: usize) -> Vec<String> {
    let all = processes();
    let mut out = Vec::new();
    let (mut cur, mut child_at) = (std::process::id(), started(std::process::id()));
    while out.len() < max {
        let Some(&(parent, _)) = all.get(&cur) else { break };
        if parent == 0 || parent == cur {
            break;
        }
        let Some((_, name)) = all.get(&parent) else { break };
        let at = started(parent);
        if at.zip(child_at).is_some_and(|(at, child)| at > child) {
            break;
        }
        out.push(name.clone());
        if at.is_none() {
            break;
        }
        (cur, child_at) = (parent, at);
    }
    out
}

// The outermost process above one of an app's name (an Electron app's
// helpers bear its name too): the climb stops at the outermost of it.
pub fn outermost_of(pid: u32, app: &str) -> u32 {
    let all = processes();
    let is_app = |p: u32| all.get(&p).is_some_and(|(_, name)| same(name, app));
    let (mut cur, mut outermost) = (pid, pid);
    for _ in 0..MAX_CHAIN {
        let Some(&(parent, _)) = all.get(&cur) else { break };
        let Some((_, name)) = all.get(&parent) else { break };
        if parent == 0 || parent == cur || ROOTS.contains(&norm(name).as_str()) || (is_app(cur) && !is_app(parent)) {
            break;
        }
        if let (Some(child), Some(at)) = (started(cur), started(parent)) {
            if at > child {
                break;
            }
        }
        outermost = parent;
        cur = parent;
    }
    outermost
}

// The process on the other end of a connection to this port: lsof's
// table of established connections, the row whose local port is the
// client's and whose remote port is ours.
pub fn client_of(client_port: u16, server_port: u16) -> Option<u32> {
    let out = std::process::Command::new("lsof").args(["-nP", &format!("-iTCP:{client_port}"), "-sTCP:ESTABLISHED", "-Fpcn"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let local = format!(":{client_port}->");
    let remote = format!(":{server_port}");
    let mut pid: Option<u32> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.trim().parse().ok();
        } else if let Some(n) = line.strip_prefix('n') {
            if n.contains(&local) && n.ends_with(&remote) {
                if let Some(pid) = pid {
                    return Some(pid);
                }
            }
        }
    }
    None
}

// The clients connected to a service (by the pid it runs as), newest
// first; the server's own chain when none is.
pub fn front_chain(server: u32, _hints: &[&str]) -> Chain {
    let Some(port) = listening_port(server) else { return chain_of(server) };
    let out = std::process::Command::new("lsof").args(["-nP", &format!("-iTCP:{port}"), "-sTCP:ESTABLISHED", "-Fpcn"]).output().ok();
    let mut clients: Vec<u32> = Vec::new();
    if let Some(out) = out {
        let text = String::from_utf8_lossy(&out.stdout);
        let mut pid: Option<u32> = None;
        for line in text.lines() {
            if let Some(p) = line.strip_prefix('p') {
                pid = p.trim().parse().ok();
            } else if let Some(n) = line.strip_prefix('n') {
                // The client side is the one whose remote is the port.
                if n.ends_with(&format!(":{port}")) {
                    if let Some(pid) = pid {
                        if pid != server && !clients.contains(&pid) {
                            clients.push(pid);
                        }
                    }
                }
            }
        }
    }
    let mut chains: Vec<Chain> = clients.into_iter().map(chain_of).filter(|c| !c.is_empty()).collect();
    chains.sort_by_key(|c| std::cmp::Reverse(c[0].1));
    chains.into_iter().next().unwrap_or_else(|| chain_of(server))
}

fn listening_port(pid: u32) -> Option<u16> {
    let out = std::process::Command::new("lsof").args(["-nP", "-a", "-p", &pid.to_string(), "-iTCP", "-sTCP:LISTEN", "-Fn"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(n) = line.strip_prefix('n') {
            if let Some((_, port)) = n.rsplit_once(':') {
                if let Ok(port) = port.trim().parse::<u16>() {
                    return Some(port);
                }
            }
        }
    }
    None
}

// Whether something listens on 127.0.0.1:port now; can't tell: true.
pub fn is_listening(port: u16) -> bool {
    match std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), std::time::Duration::from_millis(120)) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => false,
        Err(_) => true,
    }
}

// A Mac app is one window process (its helpers sit in the chain below):
// the handle is the app's pid. The first process in the chain that is
// still the one it was and is a regular app (NSRunningApplication,
// activation policy regular: an Electron helper's policy is not) is
// where the session lives; with none, the first app at all.
pub fn window_of(chain: &Chain, hints: &[&str], needs_own: bool) -> Option<isize> {
    let &(first, at) = chain.first()?;
    if needs_own && started(first) != Some(at) {
        return None;
    }
    let mut fallback: Option<u32> = None;
    for &(pid, at) in chain {
        if started(pid) != Some(at) {
            continue;
        }
        match app_policy(pid) {
            // NSApplicationActivationPolicyRegular (0).
            Some(0) => {
                *WANT.lock().unwrap() = Some((pid as isize, hints.iter().map(|h| h.to_string()).collect()));
                return Some(pid as isize);
            }
            Some(_) => {
                if fallback.is_none() {
                    fallback = Some(pid);
                }
            }
            None => {}
        }
    }
    fallback.map(|pid| {
        *WANT.lock().unwrap() = Some((pid as isize, hints.iter().map(|h| h.to_string()).collect()));
        pid as isize
    })
}

// The app's activation policy (0 regular, 1 accessory, 2 prohibited);
// None for a process that is no app (NSRunningApplication is nil).
fn app_policy(pid: u32) -> Option<isize> {
    // SAFETY: NSRunningApplication's own query; the policy getter
    // answers an NSInteger.
    unsafe {
        let app: *mut objc2::runtime::AnyObject = objc2::msg_send![objc2::class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32];
        if app.is_null() {
            return None;
        }
        let policy: isize = objc2::msg_send![app, activationPolicy];
        Some(policy)
    }
}

pub fn wake(_chain: &Chain, _hints: &[&str]) -> Option<isize> {
    None
}

pub fn windows_for(asks: &[(Chain, Vec<String>)]) -> Vec<Option<(isize, u32)>> {
    asks.iter().map(|_| None).collect()
}

pub fn still_running(pid: u32, at: u64) -> bool {
    started(pid) == Some(at)
}

// When a process started, in ms since 1970.
pub fn started_ms(pid: u32) -> Option<u64> {
    started(pid)
}

// When each running process of this app's name started (ms since 1970).
pub fn started_named(exe: &str) -> Vec<u64> {
    processes().into_iter().filter(|(_, (_, name))| same(name, exe)).filter_map(|(pid, _)| started_ms(pid)).collect()
}

// A handle found before is still the one: the process runs, same pid.
pub fn still_there(hwnd: isize, pid: u32) -> bool {
    hwnd as u32 == pid && started(pid).is_some()
}

// To the front: the app activated (all its windows), and its window
// whose title names the session raised through Accessibility when the
// person has allowed her to control the computer.
pub fn bring(hwnd: isize) -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    let pid = hwnd as u32;
    // SAFETY: NSRunningApplication's own object for the pid.
    let activated = unsafe {
        let app: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32];
        if app.is_null() {
            return false;
        }
        // NSApplicationActivateAllWindows | NSApplicationActivateIgnoringOtherApps
        let ok: bool = msg_send![app, activateWithOptions: 3usize];
        ok
    };
    let hints = WANT.lock().unwrap().as_ref().filter(|(h, _)| *h == hwnd).map(|(_, hints)| hints.clone()).unwrap_or_default();
    if !hints.is_empty() {
        raise_window(pid, &hints);
    }
    activated
}

fn raise_window(pid: u32, hints: &[String]) {
    use core_foundation::array::{CFArray, CFArrayRef};
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: *const c_void, value: *mut *mut c_void) -> i32;
        fn AXUIElementSetAttributeValue(element: CFTypeRef, attribute: *const c_void, value: CFTypeRef) -> i32;
        fn AXUIElementPerformAction(element: CFTypeRef, action: *const c_void) -> i32;
    }

    // SAFETY: the app element is ours and released; the windows array
    // and each title are owned CF objects released by TCFType.
    unsafe {
        if !AXIsProcessTrusted() {
            return;
        }
        let app = AXUIElementCreateApplication(pid as i32);
        if app.is_null() {
            return;
        }
        let _app = CFType::wrap_under_create_rule(app);
        let windows_attr = CFString::new("AXWindows");
        let mut value: *mut c_void = std::ptr::null_mut();
        if AXUIElementCopyAttributeValue(app, windows_attr.as_concrete_TypeRef() as *const c_void, &mut value) != 0 || value.is_null() {
            return;
        }
        let windows = CFArray::<CFType>::wrap_under_create_rule(value as CFArrayRef);
        let title_attr = CFString::new("AXTitle");
        let raise = CFString::new("AXRaise");
        for window in &windows {
            let mut title: *mut c_void = std::ptr::null_mut();
            if AXUIElementCopyAttributeValue(window.as_CFTypeRef(), title_attr.as_concrete_TypeRef() as *const c_void, &mut title) != 0 || title.is_null() {
                continue;
            }
            let text = CFString::wrap_under_create_rule(title as CFStringRef).to_string();
            if !hints.iter().any(|h| !h.is_empty() && text.contains(h.as_str())) {
                continue;
            }
            let el: CFTypeRef = window.as_CFTypeRef();
            let _ = AXUIElementPerformAction(el, raise.as_concrete_TypeRef() as *const c_void);
            break;
        }
    }
}

// Where the Claude desktop app keeps its records of its sessions, on a Mac.
fn desktop_stores() -> Vec<std::path::PathBuf> {
    std::env::var_os("HOME")
        .map(|h| vec![std::path::PathBuf::from(h).join("Library").join("Application Support").join("Claude").join("claude-code-sessions")])
        .unwrap_or_default()
}

fn find_desktop(dir: &std::path::Path, needle: &str, depth: u32) -> Option<String> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if depth > 0 {
                if let Some(found) = find_desktop(&path, needle, depth - 1) {
                    return Some(found);
                }
            }
            continue;
        }
        let Some(id) = name.strip_suffix(".json").filter(|n| n.starts_with("local_")) else { continue };
        let mut head = vec![0u8; 2048];
        let n = std::fs::File::open(&path).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
        if String::from_utf8_lossy(&head[..n]).contains(needle) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Some(id.to_string());
        }
    }
    None
}

// The desktop app's own id for a Claude Code session it runs (local_…),
// remembered once found.
pub fn desktop_session(cli_session: &str) -> Option<String> {
    static KNOWN: Lock<Option<HashMap<String, String>>> = Lock::new("jump::KNOWN_MACOS", None);
    if cli_session.is_empty() {
        return None;
    }
    if let Some(id) = KNOWN.lock().unwrap().as_ref().and_then(|m| m.get(cli_session)) {
        return Some(id.clone());
    }
    let needle = format!("\"cliSessionId\":\"{cli_session}\"");
    let id = desktop_stores().iter().find_map(|dir| find_desktop(dir, &needle, 3))?;
    KNOWN.lock().unwrap().get_or_insert_with(HashMap::new).insert(cli_session.to_string(), id.clone());
    Some(id)
}

pub fn open_url(url: &str) -> bool {
    std::process::Command::new("open").arg(url).status().map(|s| s.success()).unwrap_or(false)
}

pub fn cmdline_of(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "command="]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

// A hook's process chain holding Antigravity's CLI, and its command line.
pub fn agy_cli_info() -> Option<(u32, String)> {
    let named = named_chain(std::process::id(), &processes());
    for &(pid, _, ref name) in &named {
        let n = norm(name);
        if n == "agy" {
            let cmd = cmdline_of(pid).unwrap_or_default();
            return Some((pid, cmd));
        }
        if n == "node" {
            if let Some(cmd) = cmdline_of(pid) {
                if cmd.contains("antigravity-cli") || cmd.contains("agy") {
                    return Some((pid, cmd));
                }
            }
        }
    }
    None
}
