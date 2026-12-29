use crate::lock::Lock;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use super::Chain;
use crate::win32::{FileTime, Handle, Hwnd, ProcessEntry, CloseHandle, CreateToolhelp32Snapshot, EnumWindows, GetAncestor, GetCurrentThreadId, GetForegroundWindow, GetProcessTimes, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, OpenProcess, PostMessageW, Process32FirstW, Process32NextW, SetForegroundWindow, ShellExecuteW, ShowWindow};

// Where a chain stops: the processes every program runs under.
const ROOTS: [&str; 10] = [
    "explorer.exe",
    "sihost.exe",
    "svchost.exe",
    "services.exe",
    "wininit.exe",
    "winlogon.exe",
    "csrss.exe",
    "smss.exe",
    "userinit.exe",
    "system",
];
// What Codex runs its hook commands in.
const SHELLS: [&str; 6] = ["powershell.exe", "pwsh.exe", "cmd.exe", "bash.exe", "sh.exe", "conhost.exe"];
// What keeps a console window for the program under it.
const CONSOLES: [&str; 2] = ["conhost.exe", "openconsole.exe"];
const MAX_CHAIN: usize = 16;

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(pid: u32) -> i32;
    fn FreeConsole() -> i32;
    fn GetConsoleWindow() -> Hwnd;
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
}

// STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE.
const STD_HANDLES: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(
        process: Handle,
        info_class: u32,
        info: *mut c_void,
        info_len: u32,
        return_len: *mut u32,
    ) -> i32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(table: *mut c_void, size: *mut u32, order: i32, family: u32, class: u32, reserved: u32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
    fn BringWindowToTop(hwnd: Hwnd) -> i32;
    fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32;
    fn GetLastActivePopup(hwnd: Hwnd) -> Hwnd;
}

const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const AF_INET: u32 = 2;
const TCP_TABLE_OWNER_PID_ALL: u32 = 5;
const GW_OWNER: u32 = 4;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const SW_RESTORE: i32 = 9;
const SW_SHOWNORMAL: i32 = 1;
const GA_ROOTOWNER: u32 = 3;
const WM_SYSCOMMAND: u32 = 0x0112;
const SC_RESTORE: usize = 0xF120;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// Every process: its parent and its exe's name, in lower case.
fn processes() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    // SAFETY: a snapshot we close below; the entry is sized as the API asks.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == 0 || snap == -1 {
            return out;
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            out.insert(e.pid, (e.parent, String::from_utf16_lossy(&e.exe[..len]).to_lowercase()));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

// When a process started (100 ns since 1601), or None when gone or not
// ours to ask. One that has ended but whose handle someone still holds
// (a terminal's, a test's) can still be opened and still has its
// times: its exit time set, it is gone too.
fn started(pid: u32) -> Option<u64> {
    // SAFETY: a handle we close; the times are written into our own structs.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return None;
        }
        let (mut created, mut exited, mut kernel, mut user) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
        let ok = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        CloseHandle(process);
        let running = exited.low == 0 && exited.high == 0;
        (ok != 0 && running).then(|| (u64::from(created.high) << 32) | u64::from(created.low))
    }
}

// A process and the ones above it, up to what every program runs under.
// A parent never starts after its child: one that did has a reused number.
pub fn chain_of(pid: u32) -> Chain {
    named_chain(pid, &processes()).into_iter().map(|(pid, at, _)| (pid, at)).collect()
}

// The chain of a Codex session, from inside its hook command: from Codex
// up, past this command and the shell Codex runs it in. With the agent's
// own exe (`host`) up the chain, from the nearest of it: a hook of ours
// handed on by a wrapper of the person's (a node script, gone once it
// has handed the event on) is not the session's process
// (zhoupengjie/Wakuwaku#75).
pub fn hook_chain(host: Option<&str>) -> Chain {
    chain_from_hook(named_chain(std::process::id(), &processes()), host)
}

// hook_chain's cut, over the chain from the hook itself up.
pub(super) fn chain_from_hook(named: Vec<(u32, u64, String)>, host: Option<&str>) -> Chain {
    let host = host.filter(|h| named.iter().skip(1).any(|(_, _, name)| name.eq_ignore_ascii_case(h)));
    named
        .into_iter()
        .skip(1)
        .skip_while(|(_, _, name)| match host {
            Some(h) => !name.eq_ignore_ascii_case(h),
            None => SHELLS.contains(&name.as_str()),
        })
        .map(|(pid, at, _)| (pid, at))
        .collect()
}

// The names of the processes above this one, the nearest first, `max` at
// most, for her log (what started her, or a hook of hers: starts.rs):
// none past one gone, or one whose number was reused (it started after
// its child), or one not ours to ask when it started.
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

// The outermost process above one, by the processes' list (their numbers
// and parents): the app a hook runs under, past the shell and the hook
// runners that are gone a moment later (DeepSeek Harness's: server.rs
// caller_of). The app (its exe's name, `app`) ends the climb at its
// outermost process of that name (an Electron app's helpers bear its
// name too): what started it (a terminal, a script, Explorer) is not
// where the session is (DSH started from a shell went to the shell's
// console, seen 2026-10-16). A parent that started after its child,
// where both may be asked, has a reused number. Itself when nothing is
// above it.
pub fn outermost_of(pid: u32, app: &str) -> u32 {
    outermost_in(&processes(), pid, app, started)
}

// outermost_of's climb over a list of processes and their start times.
pub(super) fn outermost_in(all: &HashMap<u32, (u32, String)>, pid: u32, app: &str, started: impl Fn(u32) -> Option<u64>) -> u32 {
    let is_app = |p: u32| all.get(&p).is_some_and(|(_, name)| name.eq_ignore_ascii_case(app));
    let (mut cur, mut outermost) = (pid, pid);
    for _ in 0..MAX_CHAIN {
        let Some(&(parent, _)) = all.get(&cur) else { break };
        let Some((_, name)) = all.get(&parent) else { break };
        if parent == 0 || parent == cur || ROOTS.contains(&name.as_str()) || (is_app(cur) && !is_app(parent)) {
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

fn named_chain(pid: u32, all: &HashMap<u32, (u32, String)>) -> Vec<(u32, u64, String)> {
    let mut chain: Vec<(u32, u64, String)> = Vec::new();
    let mut cur = pid;
    while chain.len() < MAX_CHAIN {
        let Some((parent, name)) = all.get(&cur) else { break };
        if ROOTS.contains(&name.as_str()) {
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

// The process on the other end of a connection to this port: the
// client's own side, which is local too.
pub fn client_of(client_port: u16, server_port: u16) -> Option<u32> {
    let port = |v: u32| u16::from_be(v as u16);
    let mut size = 0u32;
    // SAFETY: first asking the size, then filling a buffer of that size.
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
        let mut table = vec![0u32; size as usize / 4 + 64];
        size = (table.len() * 4) as u32;
        if GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) != 0 {
            return None;
        }
        // { count, then rows of state, local address, local port, remote address, remote port, pid }
        let count = table[0] as usize;
        table[1..].chunks_exact(6).take(count).find(|row| port(row[2]) == client_port && port(row[4]) == server_port).map(|row| row[5])
    }
}

// The TCP table's rows with their processes: { state, local address,
// local port, remote address, remote port, pid }, ports as numbers.
fn tcp_rows() -> Vec<[u32; 6]> {
    let port = |v: u32| u32::from(u16::from_be(v as u16));
    let mut size = 0u32;
    // SAFETY: first asking the size, then filling a buffer of that size.
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
        let mut table = vec![0u32; size as usize / 4 + 64];
        size = (table.len() * 4) as u32;
        if GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) != 0 {
            return Vec::new();
        }
        let count = table[0] as usize;
        table[1..].chunks_exact(6).take(count).map(|r| [r[0], r[1], port(r[2]), r[3], port(r[4]), r[5]]).collect()
    }
}

// The processes connected to one that serves them on this computer
// (OpenCode's background service: its TUIs and runs): those on the other
// end of a connection to a port it listens on. Each once, itself never.
fn clients_of(server: u32) -> Vec<u32> {
    const LISTEN: u32 = 2;
    const ESTABLISHED: u32 = 5;
    let rows = tcp_rows();
    let ports: Vec<u32> = rows.iter().filter(|r| r[5] == server && r[0] == LISTEN).map(|r| r[2]).collect();
    let mut out: Vec<u32> = Vec::new();
    for r in rows.iter().filter(|r| r[0] == ESTABLISHED && r[5] != server && ports.contains(&r[4]) && r[3] == u32::from_ne_bytes([127, 0, 0, 1])) {
        if !out.contains(&r[5]) {
            out.push(r[5]);
        }
    }
    out
}

// Where a session OpenCode's service runs is shown: the chain of the
// program connected to it whose window's title names the session or its
// project, else of the one started last that has a window (a run just
// begun, the one TUI), else of the one started last; with none connected
// (one run standalone serves itself), the server's own.
pub fn front_chain(server: u32, hints: &[&str]) -> Chain {
    let all = processes();
    let chain = |pid: u32| -> Chain { named_chain(pid, &all).into_iter().map(|(pid, at, _)| (pid, at)).collect() };
    let mut chains: Vec<Chain> = clients_of(server).into_iter().map(chain).filter(|c| !c.is_empty()).collect();
    if chains.is_empty() {
        return chain(server);
    }
    // The newest first.
    chains.sort_by_key(|c| std::cmp::Reverse(c[0].1));
    let windows = windows();
    let shown: Vec<(usize, isize)> = chains.iter().enumerate().filter_map(|(i, c)| window_in(c, hints, true, &all, &windows).map(|w| (i, w))).collect();
    let named = shown.iter().find(|(_, hwnd)| {
        windows.iter().find(|w| w.hwnd == *hwnd).is_some_and(|w| hints.iter().any(|h| !h.is_empty() && w.title.contains(h)))
    });
    let at = named.or(shown.first()).map_or(0, |(i, _)| *i);
    chains.swap_remove(at)
}

// Whether something listens on 127.0.0.1:port (or every address) now, as
// Windows' table of them says: a hook's way to know she is up without
// trying her port, which Windows gives up on only after 2 s when no one
// listens. Can't tell: true (try).
pub fn is_listening(port: u16) -> bool {
    const TCP_TABLE_BASIC_LISTENER: u32 = 0;
    let mut size = 0u32;
    // SAFETY: first asking the size, then filling a buffer of that size.
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET, TCP_TABLE_BASIC_LISTENER, 0);
        let mut table = vec![0u32; size as usize / 4 + 64];
        size = (table.len() * 4) as u32;
        if GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_BASIC_LISTENER, 0) != 0 {
            return true;
        }
        // { count, then rows of state, local address, local port, remote address, remote port }
        let count = table[0] as usize;
        let local = |addr: u32| addr == 0 || addr == u32::from_ne_bytes([127, 0, 0, 1]);
        table[1..].chunks_exact(5).take(count).any(|row| u16::from_be(row[2] as u16) == port && local(row[1]))
    }
}

struct Window {
    hwnd: isize,
    pid: u32,
    title: String,
}

extern "system" fn collect(hwnd: Hwnd, param: isize) -> i32 {
    // SAFETY: param is the Vec windows() passed; the window handle comes from EnumWindows.
    unsafe {
        let list = &mut *(param as *mut Vec<Window>);
        let is_tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
        if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() || is_tool {
            return 1;
        }
        let mut text = [0u16; 512];
        let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
        if len <= 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        list.push(Window { hwnd: hwnd as isize, pid, title: String::from_utf16_lossy(&text[..len as usize]) });
    }
    1
}

// The visible top-level windows, front to back, with titles; none of ours.
fn windows() -> Vec<Window> {
    let mut list: Vec<Window> = Vec::new();
    // SAFETY: collect() only runs during this call, while list lives.
    unsafe {
        EnumWindows(collect, &mut list as *mut Vec<Window> as isize);
    }
    let me = std::process::id();
    list.retain(|w| w.pid != me);
    list
}

// The window a session runs in: the first process up its chain (still the
// same one) with a window, or a console window kept for it.
pub fn window_of(chain: &Chain, hints: &[&str], needs_own: bool) -> Option<isize> {
    window_in(chain, hints, needs_own, &processes(), &windows())
}

// The windows of several sessions at once: the processes and the
// windows listed once for all of them (listed again for each session,
// every three seconds, they were most of the taskbar's idle work). Each
// found window comes with its process, to see later that it is still
// the same (still_there).
pub fn windows_for(asks: &[(Chain, Vec<String>)]) -> Vec<Option<(isize, u32)>> {
    if asks.is_empty() {
        return Vec::new();
    }
    let all = processes();
    let windows = windows();
    asks.iter()
        .map(|(chain, hints)| {
            let hints: Vec<&str> = hints.iter().map(String::as_str).collect();
            window_in(chain, &hints, true, &all, &windows).map(|hwnd| (hwnd, pid_of_window(hwnd)))
        })
        .collect()
}

fn pid_of_window(hwnd: isize) -> u32 {
    let mut pid = 0u32;
    // SAFETY: our own out-parameter.
    unsafe { GetWindowThreadProcessId(hwnd as Hwnd, &mut pid) };
    pid
}

// A session's own process still the one it was: running, started when
// the chain says (its number not reused).
pub fn still_running(pid: u32, at: u64) -> bool {
    started(pid) == Some(at)
}

// When a process started, in ms since 1970 (a FILETIME counts 100 ns
// since 1601); None when gone or not ours to ask.
pub fn started_ms(pid: u32) -> Option<u64> {
    started(pid).map(|at| (at / 10_000).saturating_sub(11_644_473_600_000))
}

// When each running process of this exe's name started (ms since 1970),
// those that may be asked: whether an app runs, and since when
// (connection/dsh.rs dsh_view).
pub fn started_named(exe: &str) -> Vec<u64> {
    let exe = exe.to_lowercase();
    processes().into_iter().filter(|(_, (_, name))| *name == exe).filter_map(|(pid, _)| started_ms(pid)).collect()
}

// A window found before is still the one: there, shown, of the same process.
pub fn still_there(hwnd: isize, pid: u32) -> bool {
    // SAFETY: plain queries.
    let shown = unsafe { IsWindowVisible(hwnd as Hwnd) != 0 };
    shown && pid_of_window(hwnd) == pid
}

fn window_in(chain: &Chain, hints: &[&str], needs_own: bool, all: &HashMap<u32, (u32, String)>, windows: &[Window]) -> Option<isize> {
    // Its own process gone, the session is over: no window is its.
    let &(first, at) = chain.first()?;
    if needs_own && started(first) != Some(at) {
        return None;
    }
    for &(pid, at) in chain {
        if started(pid) != Some(at) {
            continue;
        }
        let consoles: Vec<u32> = all.iter().filter(|(_, (parent, name))| *parent == pid && CONSOLES.contains(&name.as_str())).map(|(p, _)| *p).collect();
        let its: Vec<&Window> = windows.iter().filter(|w| w.pid == pid || consoles.contains(&w.pid)).collect();
        if !its.is_empty() {
            let named = hints.iter().filter(|h| !h.is_empty()).find_map(|h| its.iter().find(|w| w.title.contains(h)));
            return named.or(its.first()).map(|w| w.hwnd);
        }
        if let Some(hwnd) = console_window(pid) {
            return Some(hwnd);
        }
    }
    None
}

// A session whose app keeps its window in the tray (Codex's desktop app,
// hidden there: no window to find), its own process still running: the
// app started again by its app id, the first one up the chain (still
// the same) that Windows knows as a packaged app's, below any shell
// (above one is the terminal the agent runs in, which would open a new
// window); one of it at a time, it shows the window it has. That window
// then looked for, 2 s at most (zhoupengjie/Wakuwaku#75).
pub fn wake(chain: &Chain, hints: &[&str]) -> Option<isize> {
    let &(first, at) = chain.first()?;
    if started(first) != Some(at) {
        return None;
    }
    let all = processes();
    let id = chain
        .iter()
        .take_while(|(pid, _)| !all.get(pid).is_some_and(|(_, name)| SHELLS.contains(&name.as_str())))
        .filter(|&&(pid, at)| started(pid) == Some(at))
        .find_map(|&(pid, _)| crate::app_id::process_app_id(pid))?;
    crate::app_id::with_com();
    if !open_url(&format!("shell:AppsFolder\\{id}")) {
        return None;
    }
    let asked = std::time::Instant::now();
    while asked.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(hwnd) = window_of(chain, hints, true) {
            return Some(hwnd);
        }
    }
    None
}

// The window a process's console shows in: the terminal's that hosts it
// (it owns the console's window), or the console's own. Never
// while this program has a console of its own (a debug build): it would
// have to let go of it to look.
//
// Attaching makes the console's handles her standard ones, and letting
// go closes them without putting hers back: their numbers, reused for a
// file she opens after, were her stderr, and a write there was refused
// (os error 5), which eprintln! takes for a panic. tray-icon's, its
// icon not removed as she quit on her taskbar, ended her so
// (zhoupengjie/Wakuwaku#100). So hers (none, in a release build) are put
// back as they were.
fn console_window(pid: u32) -> Option<isize> {
    static ONE_AT_A_TIME: Lock<()> = Lock::new("jump::ONE_AT_A_TIME", ());
    let _one = ONE_AT_A_TIME.lock().unwrap();
    // SAFETY: attached only for these few calls, and let go of again;
    // the standard handles put back are the ones she had.
    unsafe {
        if !GetConsoleWindow().is_null() {
            return None;
        }
        let hers = STD_HANDLES.map(|which| GetStdHandle(which));
        if AttachConsole(pid) == 0 {
            return None;
        }
        let console = GetConsoleWindow();
        FreeConsole();
        for (which, handle) in STD_HANDLES.into_iter().zip(hers) {
            SetStdHandle(which, handle);
        }
        if console.is_null() {
            return None;
        }
        // A terminal's that owns it first: Windows Terminal 1.24's says
        // it is visible too (seen in the test VM, 2026-10-15), and to the
        // front it is nothing to see, its terminal left minimized.
        let owner = GetAncestor(console, GA_ROOTOWNER);
        if !owner.is_null() && owner != console && IsWindowVisible(owner) != 0 {
            return Some(owner as isize);
        }
        (IsWindowVisible(console) != 0).then_some(console as isize)
    }
}

// To the front, restored if minimized. Windows hands the foreground only
// to the one who has it (or was last clicked); else borrow its input.
pub fn bring(hwnd: isize) -> bool {
    let h = hwnd as Hwnd;
    // SAFETY: a window handle just found; a stale one only makes the calls fail.
    unsafe {
        if IsIconic(h) != 0 {
            // Asked to restore itself, as Windows' taskbar and Win+Tab
            // ask: a program drawing its own frame (WeGame, Xunyou) stays
            // minimized when restored from outside. Some take a while
            // (WeGame, past 300 ms), and a restore forced meanwhile undoes
            // theirs: forced only once it has had its time.
            PostMessageW(h, WM_SYSCOMMAND, SC_RESTORE, 0);
            let asked = std::time::Instant::now();
            while IsIconic(h) != 0 && asked.elapsed() < std::time::Duration::from_millis(1500) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
        }
        // Its dialog, should one be open in it, as Windows' taskbar does.
        let popup = GetLastActivePopup(h);
        let h = if !popup.is_null() && IsWindowVisible(popup) != 0 { popup } else { h };
        // The switch itself may land a moment later: its answer is the one to go by.
        if SetForegroundWindow(h) != 0 {
            return true;
        }
        let front = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(front, std::ptr::null_mut());
        let mine = GetCurrentThreadId();
        let attached = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, 1) != 0;
        BringWindowToTop(h);
        let brought = SetForegroundWindow(h) != 0;
        if attached {
            AttachThreadInput(mine, theirs, 0);
        }
        brought || GetForegroundWindow() == h
    }
}

// Where the Claude desktop app keeps its records of sessions: its own
// folder, or the one Windows gives it as an installed (MSIX) app.
fn desktop_stores() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(roaming) = std::env::var_os("APPDATA") {
        out.push(PathBuf::from(roaming).join("Claude").join("claude-code-sessions"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let packages = PathBuf::from(local).join("Packages");
        for entry in std::fs::read_dir(&packages).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("Claude_") {
                out.push(entry.path().join("LocalCache").join("Roaming").join("Claude").join("claude-code-sessions"));
            }
        }
    }
    out
}

fn find_desktop(dir: &Path, needle: &str, depth: u32) -> Option<String> {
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
        // The ids are at the top of the record; the rest can be long.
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
    static KNOWN: Lock<Option<HashMap<String, String>>> = Lock::new("jump::KNOWN", None);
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
    let (op, file) = (wide("open"), wide(url));
    // SAFETY: two NUL-terminated strings that outlive the call.
    unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) > 32 }
}

// Read a process's command line (Windows 8.1+ ProcessCommandLineInformation = 60).
pub fn cmdline_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return None;
        }
        let mut ret_len = 0u32;
        let mut buf = vec![0u8; 4096];
        let mut status = NtQueryInformationProcess(process, 60, buf.as_mut_ptr().cast(), buf.len() as u32, &mut ret_len);
        if (status as u32 == 0xC0000023 || ret_len > buf.len() as u32) && ret_len > 0 {
            buf.resize(ret_len as usize + 64, 0);
            status = NtQueryInformationProcess(process, 60, buf.as_mut_ptr().cast(), buf.len() as u32, &mut ret_len);
        }
        CloseHandle(process);
        if status != 0 || ret_len < std::mem::size_of::<UnicodeString>() as u32 {
            return None;
        }
        let us = &*(buf.as_ptr() as *const UnicodeString);
        if us.buffer.is_null() || us.length == 0 {
            return None;
        }
        let slice = std::slice::from_raw_parts(us.buffer, (us.length / 2) as usize);
        Some(String::from_utf16_lossy(slice))
    }
}

// Check whether the hook's process chain includes `agy` (CLI), and return any flags found in its command line.
pub fn agy_cli_info() -> Option<(u32, String)> {
    let all = processes();
    let named = named_chain(std::process::id(), &all);
    for &(pid, _, ref name) in &named {
        let n = name.to_lowercase();
        if n == "agy.exe" || n == "agy" {
            let cmd = cmdline_of(pid).unwrap_or_default();
            return Some((pid, cmd));
        }
        if n == "node.exe" || n == "node" {
            if let Some(cmd) = cmdline_of(pid) {
                if cmd.contains("antigravity-cli") || cmd.contains("agy") {
                    return Some((pid, cmd));
                }
            }
        }
    }
    None
}
