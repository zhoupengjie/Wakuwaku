//! Her early process roles. A helper, guard or duplicate instance must
//! return before the async runtime or a window is created.
use std::path::PathBuf;

use crate::agents::{connection, hooks, jump};
use crate::shared::DEFAULT_PORT;
use crate::{crash, data, detach, hw, icons, lhm_setup, logon, sensors, server, shell, starts, updates};

pub struct Desktop {
    pub dir: PathBuf,
    pub port: u16,
    pub listener: waku_bridge::Listener,
    pub at_login: Option<&'static str>,
    pub started_by: String,
    pub cleared: Option<String>,
}

pub fn run(start: impl FnOnce(Desktop)) {
    // Her exe again, as the taskbar's guard (shell.rs): it waits for her to
    // end, and gives Windows' taskbar back if she could not; and sees
    // whether she stops answering or crashed (crash.rs; her data folder is
    // the file's).
    let args: Vec<String> = std::env::args().collect();
    if let Some((pid, file)) = shell::guard_args(&args) {
        let data = file.parent().map(PathBuf::from).unwrap_or_default();
        let after = data.clone();
        let mut hang = crash::Hang::default();
        // Her main thread or her taskbar's not answering ten seconds while
        // her taskbar holds the strip: Windows' own shown again meanwhile.
        let mut back = shell::HangBack::default();
        let watch = || {
            let hung = hang.look(&data, pid);
            back.look(file, pid, hung, |line| crash::guard_said(&data, line));
        };
        shell::guard(pid, file, watch, || drop(icons::hold(&data)), move |code, started| crash::after_exit(&after, pid, code, started));
        // Her desktop's icons as they were, should she have left them moved (icons.rs).
        icons::given_back(&data);
        return;
    }
    // One whole reading of the monitor's built-in sensors as JSON, then
    // gone (hw.rs): to check them on real hardware without starting her.
    // Printed (the exe has no console of its own: piped, or redirected),
    // and written to a file when one is named after it.
    if let Some(at) = args.iter().position(|a| a == hw::DUMP_FLAG) {
        let dump = serde_json::to_string_pretty(&waku_monitor::monitor::hw_dump()).unwrap_or_default();
        println!("{dump}");
        if let Some(file) = args.get(at + 1) {
            let _ = std::fs::write(file, &dump);
        }
        return;
    }
    // The sensor helper and its elevated setup/removal (sensors.rs, #18 part
    // B): each ends without starting a pet. The helper takes her port and
    // data folder; the setup takes the port, the user's SID and the data
    // folder (and "pawnio" to install the driver first); the removal the SID
    // and the folder.
    if let Some(at) = args.iter().position(|a| a == sensors::SENSORS_FLAG) {
        let port = args.get(at + 1).and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        let data = args.get(at + 2).map(PathBuf::from).unwrap_or_else(data::folder);
        return sensors::run_helper(port, &data);
    }
    if let Some(at) = args.iter().position(|a| a == sensors::SETUP_FLAG) {
        let port = args.get(at + 1).and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        let sid = args.get(at + 2).cloned().unwrap_or_default();
        let data = args.get(at + 3).map(PathBuf::from).unwrap_or_else(data::folder);
        let with_pawnio = args.iter().any(|a| a == "pawnio");
        return sensors::run_setup(port, &sid, &data, with_pawnio);
    }
    if let Some(at) = args.iter().position(|a| a == sensors::REMOVE_FLAG) {
        let sid = args.get(at + 1).cloned().unwrap_or_default();
        let data = args.get(at + 2).map(PathBuf::from).unwrap_or_else(data::folder);
        return sensors::run_remove(&sid, &data);
    }
    // One step for LibreHardwareMonitor run as administrator (lhm_setup.rs
    // admin: put in Program Files, its config, its task, removed), then
    // gone with its exit code; nothing of her started.
    if let Some(at) = args.iter().position(|a| a == lhm_setup::ADMIN_FLAG) {
        std::process::exit(lhm_setup::admin(&args[at + 1..]));
    }
    let port: u16 = std::env::var("WAKUWAKU_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
    if let Some(at) = args.iter().position(|a| a == connection::ENSURE_FLAG) {
        return hooks::ensure_running(port, &args[at + 1..]);
    }
    if args.iter().any(|a| a == connection::CODEX_FLAG) {
        return hooks::codex_hook(port);
    }
    if let Some(at) = args.iter().position(|a| a == connection::AGY_FLAG) {
        return hooks::agy_hook(port, args.get(at + 1).map_or("", String::as_str));
    }
    if let Some(at) = args.iter().position(|a| a == connection::ZCODE_FLAG) {
        return hooks::zcode_hook(port, args.get(at + 1).map_or("", String::as_str));
    }
    if let Some(at) = args.iter().position(|a| a == connection::DSH_FLAG) {
        return hooks::dsh_hook(port, args.get(at + 1).map_or("", String::as_str));
    }
    if let Some(at) = args.iter().position(|a| a == connection::REASONIX_FLAG) {
        return hooks::reasonix_hook(port, args.get(at + 1).map_or("", String::as_str));
    }

    // Started at login (logon.rs): by her logon task, or by the Run value.
    // The task's, with start at login turned off since (the Run value taken
    // away, or turned off in Task Manager), takes the task away and goes.
    let at_login = logon::started_by(&args);
    if at_login == Some(logon::BY_TASK) && logon::login_task_unwanted() {
        eprintln!("wakuwaku: started by her logon task, but start at login is off: the task is taken away");
        return;
    }

    // In the job of whoever started her (a hook of an older her, a terminal,
    // an app's shell, the Task Scheduler), which may end her as it closes:
    // started again out of it, once, and this copy goes (detach.rs). Not run
    // from the source tree (cargo run waits on this copy), nor started by an
    // update or a restart: the one before her saw to its own job as it
    // started, and hers is that one's.
    // What started her goes with it (starts.rs: the one that stays has
    // this copy above it, not that).
    let after_update = args.iter().any(|a| a == updates::AFTER_UPDATE);
    if !after_update && !args.iter().any(|a| a == detach::FLAG) && !data::from_source() && detach::should_leave() {
        let by = starts::by_of(&args).is_none().then(|| starts::starter(&args, || jump::parent_names(3)));
        let by = by.iter().flat_map(|by| [starts::BY_FLAG, by.as_str()]);
        let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).chain(by).chain([detach::FLAG]).collect();
        if let Ok(exe) = data::exe() {
            if detach::spawn(&exe, &rest) {
                return;
            }
        }
    }

    // Started by an update: the one it replaces told she is up, and waited
    // for, so this one gets the port (and the taskbar), not just wakes that one.
    updates::wait_after_update(&args, port);

    let dir = data::folder();
    let _ = std::fs::create_dir_all(&dir);

    // One pet at a time: whoever holds the port is the pet. Started again
    // while she runs: she comes back into sight, and this copy leaves. The
    // second of the two starts at login (her logon task, then the Run value)
    // leaves without a word: she is just up, and she may be out on the
    // desktop where she was left, which coming back would undo.
    let listener = match server::listen(port) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("wakuwaku: port {port} is taken ({err}); another pet is up");
            if at_login.is_none() {
                let _ = ureq::post(&format!("http://127.0.0.1:{port}/come-home")).send_empty();
            }
            return;
        }
    };

    // She is up: quit by choice before, she is wanted again now (by hand,
    // at login, an update), and the sessions' hooks may start her from here
    // on. Who started her, said once she is (starts.rs).
    let cleared = data::clear_quit(&dir);
    let started_by = starts::starter(&args, || jump::parent_names(3));

    // Started as the exe an update left, its new one gone since: her own
    // name back before anything names her exe (updates.rs).
    updates::take_name_back(&dir);

    // Her crashes caught from here on, and a guard to see her end while
    // her reports can go and are not off (the taskbar home starts one
    // anyway): crash.rs.
    crash::install(&dir);
    if crash::wants_guard(&dir) {
        shell::spawn_guard(&dir.join("taskbar.json"));
    }

    start(Desktop { dir, port, listener, at_login, started_by, cleared });
}
