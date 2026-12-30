// Login, logs and a bounded shutdown, including a repeated quit.
use super::*;

impl Shared {
    // Writing debug.log (debug.on in her data folder as she started).
    pub fn is_logging(&self) -> bool {
        self.is_logging
    }

    // Whether she keeps start at login to where she is (logon.rs):
    // on her own port, with her own data folder; a test's copy on another
    // port, or with a folder of its own, leaves it as it is.
    pub fn keeps_login(&self) -> bool {
        !cfg!(all(windows, feature = "hybrid")) && self.port == DEFAULT_PORT && std::env::var_os("WAKUWAKU_USER_DATA").is_none()
    }

    // Start at login kept up as she starts, off the thread starting her
    // (logged too: how long after the logon she came up and what started
    // her, `by`: logon::started_by).
    pub fn keep_login(self: &Arc<Self>, by: Option<&'static str>) {
        let sh = self.clone();
        spawn_named("login", move || {
            if let Some(since) = logon::since_logon() {
                sh.log(&format!("started {} after logon{}", logon::how_long(since), logon::said_by(by)));
            }
            if !sh.keeps_login() {
                return;
            }
            for line in logon::login_at_start() {
                sh.log(&format!("login: {line}"));
            }
        });
    }

    // A line in recent.log always (what a crash report tells of what came
    // before, crash.rs), and in debug.log while debugging.
    pub fn log(&self, line: &str) {
        let whole = format!("{} [tauri] {line}\n", now_ms());
        crash::tail(&self.dir, &whole);
        if !self.is_logging {
            return;
        }
        // A whole line in one write, one at a time: written in its parts
        // (writeln!), two threads' lines in the same moment came out woven
        // into each other (2026-10-11, the quit's steps). The file is kept
        // open (it was opened and closed for every line); opened again
        // should a write fail (the file taken away).
        // Taken inside other locks (a line is said from anywhere), nothing
        // inside it: ranked so (lock.rs).
        static LOG: Lock<Option<std::fs::File>> = Lock::ranked("shared::LOG", crate::lock::LEAF, None);
        let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
        let written = log.as_mut().is_some_and(|f| f.write_all(whole.as_bytes()).is_ok());
        if !written {
            *log = OpenOptions::new().create(true).append(true).open(self.dir.join("debug.log")).ok();
            if let Some(f) = log.as_mut() {
                let _ = f.write_all(whole.as_bytes());
            }
        }
    }

    // Quit (the menu's Quit and POST /quit by choice; POST /quit?wake=1, an
    // update's or a restart's handover so that a session may start her:
    // data.rs note_quit; `why`, for the mark and the log), never taking
    // longer than 8 s: a quit once hung (80 s, Windows' taskbar with it,
    // 2026-10-11). Ended then, whatever is stuck; the guard gives Windows'
    // taskbar back once she is gone. A second quit while one is under way
    // does nothing more, but mark one by choice.
    pub fn quit(self: &Arc<Self>, how: data::Quit, why: &str) {
        let first = !QUITTING.swap(true, Ordering::SeqCst);
        data::note_quit(&self.dir, how, first, why);
        let after = match how {
            data::Quit::ByChoice => "by choice: no session's hook starts her until she is opened again",
            data::Quit::Wakeable => "a session may start her again",
        };
        if !first {
            if how == data::Quit::ByChoice {
                self.log(&format!("quitting already; {why}: {after}"));
            }
            return;
        }
        self.log(&format!("quitting ({why}), {after}"));
        let watched = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
            watched.log("quitting: not done in 8 s: ended");
            end_now();
        });
        // The handover first (the taskbar's dust over Windows' shown again,
        // two seconds at most), off the main thread: its events reach the
        // page through it.
        let going = self.clone();
        std::thread::spawn(move || {
            #[cfg(all(windows, feature = "hybrid"))]
            if crate::hybrid::active() {
                crate::hybrid::shutdown();
                going.app.exit(0);
                return;
            }
            island::handoff_out(&going);
            going.app.exit(0);
        });
    }
}

// This process ended at once, whatever its threads are doing.
// Quitting once: a second quit (the tray, an update) while the first hands over does nothing.
static QUITTING: AtomicBool = AtomicBool::new(false);

fn end_now() -> ! {
    #[cfg(windows)]
    {
        use crate::win32::{GetCurrentProcess, TerminateProcess};

        // SAFETY: this process's own pseudo-handle.
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
    std::process::exit(0)
}
