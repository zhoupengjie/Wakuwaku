// To a session's window: the terminal, the editor or the app it runs in,
// brought to the front when you click the session. Windows and macOS.
//
// Each session remembers its process and the processes above it (its
// chain), each with when it started, so a number Windows has handed to
// another process since is not mistaken for it:
//   Claude Code   the process on the other end of the hook's connection
//                 (server.rs), found in the TCP table
//   Codex         the hook command's own parents, from Codex up, past the
//                 shell it runs hooks in (hooks.rs codex_hook); Antigravity's,
//                 ZCode's and Reasonix's the same (Reasonix Studio's: its
//                 kernel, then the app's window process)
//   OpenCode      a program connected to its background service, where her
//                 plugin runs (front_chain): its TUI, or the run
//   DeepSeek H.   as Claude Code's, the hook on the other end of the
//                 connection (its sandbox keeps it from looking above
//                 itself): the outermost process above it, the app
//                 (server.rs caller_of)
// Going there, while the session's own process (the chain's first) still
// runs: the first process up the chain, still the same one, that has
// a window of its own (or a console window, kept by a conhost under it);
// with several (VS Code, Windows Terminal), the one whose title names the
// session or its project. Else the window its console belongs to: Windows
// Terminal hosts a console started outside it, and owns the console's
// hidden window. A session of the Claude desktop app also has the
// app open it (claude://code/continue?session=local_…), found by its id in
// the app's own records of its sessions.

pub use waku_foundation::Chain;

// Where Codex's hook command puts its chain in the event it hands on.
pub const CODEX_CHAIN: &str = "wakuwaku_chain";

#[cfg(windows)]
#[path = "jump/windows.rs"]
mod imp;

// A Mac's process list is libproc's (proc_listallpids, proc_pidinfo); the
// session's app is the first process in its chain that is a running app
// (NSRunningApplication), brought to the front with activateWithOptions:
// and, when Accessibility allows seeing its windows, the one whose title
// names the session raised (AXUIElement). TCP peers come from lsof.
#[cfg(target_os = "macos")]
#[path = "jump/macos.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "macos")))]
#[path = "jump/other.rs"]
mod imp;

pub use imp::{agy_cli_info, chain_of, client_of, front_chain, hook_chain, is_listening, outermost_of, parent_names, started_ms, started_named, still_running, still_there, windows_for};

// A window to the front, restored if minimized (the taskbar's buttons).
pub fn bring_window(hwnd: isize) -> bool {
    imp::bring(hwnd)
}

// A web address opened in the default browser, as Windows opens one
// (ShellExecute; no console of ours in between).
pub fn open_url(url: &str) -> bool {
    imp::open_url(url)
}

// A chain as the hooks' messages carry it: [[pid, started], ...].
pub fn chain_json(chain: &Chain) -> serde_json::Value {
    serde_json::Value::Array(chain.iter().map(|&(pid, at)| serde_json::json!([pid, at])).collect())
}

pub fn chain_from_json(value: Option<&serde_json::Value>) -> Chain {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| Some((u32::try_from(i.get(0)?.as_u64()?).ok()?, i.get(1)?.as_u64()?)))
                .take(16)
                .collect()
        })
        .unwrap_or_default()
}

// To the session: its window to the front, its app woken from the tray
// first should its window be there; for a session of the Claude desktop
// app, the app opens it too. True when anything was found to go to.
pub fn go(session: &str, chain: &Chain, hints: &[&str]) -> bool {
    // The desktop app's session is the app's to show, its process running or not.
    let desktop = imp::desktop_session(session);
    let window = imp::window_of(chain, hints, desktop.is_none()).or_else(|| desktop.is_none().then(|| imp::wake(chain, hints)).flatten());
    let brought = window.is_some_and(imp::bring);
    let opened = desktop.is_some_and(|id| imp::open_url(&format!("claude://code/continue?session={id}")));
    brought || opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_travel_as_json() {
        let chain: Chain = vec![(1234, 133_000_000_000_000_000), (88, 133_000_000_000_000_001)];
        assert_eq!(chain_from_json(Some(&chain_json(&chain))), chain);
        assert!(chain_from_json(Some(&serde_json::json!([[1], "x", [-1, 2]]))).is_empty());
        assert!(chain_from_json(None).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn this_process_has_a_chain() {
        let chain = chain_of(std::process::id());
        assert_eq!(chain.first().map(|c| c.0), Some(std::process::id()));
        assert!(chain.windows(2).all(|w| w[0].1 >= w[1].1), "a parent never starts after its child");
    }

    // A Mac's chain from libproc: this process first, parents started no
    // later, the time in ms since 1970, and the names above it.
    #[cfg(target_os = "macos")]
    #[test]
    fn this_process_has_a_chain_on_a_mac() {
        let chain = chain_of(std::process::id());
        assert_eq!(chain.first().map(|c| c.0), Some(std::process::id()));
        assert!(chain.windows(2).all(|w| w[0].1 >= w[1].1), "a parent never starts after its child");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let at = started_ms(std::process::id()).unwrap();
        assert!(at <= now && now - at < 3_600_000, "{at} {now}");
        assert!(still_running(std::process::id(), at));
        assert!(!parent_names(3).is_empty(), "cargo and a shell are above the tests");
    }

    #[cfg(windows)]
    #[test]
    fn when_a_process_started() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let at = started_ms(std::process::id()).unwrap();
        assert!(at <= now && now - at < 3_600_000, "{at} {now}");
        // This test's own exe, by its name, among them.
        let exe = std::env::current_exe().unwrap();
        assert!(started_named(&exe.file_name().unwrap().to_string_lossy().to_uppercase()).contains(&at));
        assert!(started_named("no such app.exe").is_empty());
        assert_eq!(started_ms(u32::MAX - 3), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_outermost_process_above_this_one() {
        // Above this test: cargo, a shell, a terminal… up to what all run under.
        let top = outermost_of(std::process::id(), "no such app.exe");
        assert_ne!(top, std::process::id());
        assert!(chain_of(std::process::id()).iter().any(|&(pid, _)| pid == top) || chain_of(top).len() == 1);
        // None such: itself.
        assert_eq!(outermost_of(u32::MAX - 3, "no such app.exe"), u32::MAX - 3);
    }

    // DeepSeek Harness's hook (wakuwaku ← pwsh ← runner ← host ← the app,
    // its helpers bearing its name) climbs to the app's outermost process
    // and no further, whoever started the app; with no app above it, up to
    // what all run under.
    #[cfg(windows)]
    #[test]
    fn the_climb_stops_at_the_app() {
        use std::collections::HashMap;
        let app = "DeepSeek Harness.exe";
        let list = |pairs: &[(u32, u32, &str)]| pairs.iter().map(|&(pid, parent, name)| (pid, (parent, name.to_string()))).collect::<HashMap<_, _>>();
        // Each started after its parent (a higher number here).
        let started = |pid: u32| Some(u64::from(pid) * 10);
        let from_explorer = list(&[(9, 8, "wakuwaku.exe"), (8, 7, "pwsh.exe"), (7, 6, "deepseek harness.exe"), (6, 5, "deepseek harness.exe"), (5, 4, "explorer.exe")]);
        assert_eq!(super::imp::outermost_in(&from_explorer, 9, app, started), 6);
        let from_a_shell = list(&[(9, 8, "wakuwaku.exe"), (8, 7, "pwsh.exe"), (7, 6, "deepseek harness.exe"), (6, 5, "deepseek harness.exe"), (5, 4, "pwsh.exe"), (4, 3, "windowsterminal.exe"), (3, 2, "explorer.exe")]);
        assert_eq!(super::imp::outermost_in(&from_a_shell, 9, app, started), 6);
        let no_app = list(&[(9, 8, "wakuwaku.exe"), (8, 7, "pwsh.exe"), (7, 6, "cmd.exe"), (6, 5, "explorer.exe")]);
        assert_eq!(super::imp::outermost_in(&no_app, 9, app, started), 7);
    }

    // Codex's hook (wakuwaku ← shell ← codex): its chain from Codex up; a
    // wrapper of the person's between (wakuwaku ← node ← pwsh ← codex,
    // zhoupengjie/Wakuwaku#75) cut away too. No Codex above, or no host
    // asked: past the shells only, as before.
    #[cfg(windows)]
    #[test]
    fn a_hook_chain_starts_at_its_host() {
        let named = |names: &[&str]| names.iter().enumerate().map(|(i, n)| (100 - i as u32, 1_000 - i as u64, n.to_string())).collect::<Vec<_>>();
        let pids = |chain: Chain| chain.into_iter().map(|(pid, _)| pid).collect::<Vec<_>>();
        let plain = named(&["wakuwaku.exe", "pwsh.exe", "codex.exe", "codex.exe"]);
        assert_eq!(pids(super::imp::chain_from_hook(plain.clone(), Some("codex.exe"))), [98, 97]);
        assert_eq!(pids(super::imp::chain_from_hook(plain, None)), [98, 97]);
        let wrapped = named(&["wakuwaku.exe", "node.exe", "pwsh.exe", "codex.exe", "codex.exe"]);
        assert_eq!(pids(super::imp::chain_from_hook(wrapped.clone(), Some("codex.exe"))), [97, 96]);
        assert_eq!(pids(super::imp::chain_from_hook(wrapped, None)), [99, 98, 97, 96]);
        let no_host = named(&["wakuwaku.exe", "node.exe", "cmd.exe", "windowsterminal.exe"]);
        assert_eq!(pids(super::imp::chain_from_hook(no_host, Some("codex.exe"))), [99, 98, 97]);
    }

    #[cfg(windows)]
    #[test]
    fn a_port_listened_on_is_seen() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_listening(port));
        drop(listener);
        assert!(!cfg!(windows) || !is_listening(port));
    }

    // How long a hook's look at where it runs takes (cargo test -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn how_long_a_hook_chain_takes() {
        let t = std::time::Instant::now();
        for _ in 0..20 {
            let _ = hook_chain(None);
        }
        println!("hook_chain: {:?} each", t.elapsed() / 20);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            let _ = is_listening(47213);
        }
        println!("is_listening: {:?} each", t.elapsed() / 20);
    }

    // Windows' TCP table: elsewhere client_of knows no connection's process.
    #[cfg(windows)]
    #[test]
    fn a_connection_names_its_client() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server_port = server.local_addr().unwrap().port();
        let client = std::net::TcpStream::connect(("127.0.0.1", server_port)).unwrap();
        let client_port = client.local_addr().unwrap().port();
        assert_eq!(client_of(client_port, server_port), Some(std::process::id()));
    }
}
