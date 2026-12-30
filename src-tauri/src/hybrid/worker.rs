//! Each renderer has a pair of anonymous pipes and its own kill-on-close job.
//! A stalled Present must not block her event loop, tray or the other renderer.
use super::{mailbox::Outbox, Message};
use std::{
    cell::RefCell,
    io,
    mem::size_of,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command as Spawn, Stdio},
    ptr,
    sync::{mpsc::SyncSender, Arc},
    thread,
    time::{Duration, Instant},
};
use waku_desktop::hybrid::{pipe, Adapter, Command, Rect, Role, State};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, POINT, RECT, WAIT_OBJECT_0},
    Graphics::Gdi::ClientToScreen,
    System::{
        JobObjects::*,
        Threading::{WaitForSingleObject, CREATE_NO_WINDOW},
    },
    UI::WindowsAndMessaging::{GetClientRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible},
};

struct Job(HANDLE);

impl Job {
    fn attach(process: &Child) -> io::Result<Self> {
        // SAFETY: no inherited handles or name. The limit record lives through
        // the call. Child's process handle is owned by Child.
        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
                || AssignProcessToJobObject(handle, process.as_raw_handle()) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the last job handle belongs to this worker.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

thread_local! {
    // The controller owns both panels on one thread. Only retiring processes
    // count here: her visible panel and a candidate can still run together.
    static RETIRING: RefCell<Vec<Child>> = const { RefCell::new(Vec::new()) };
}

fn exited(handle: &impl AsRawHandle, millis: u32) -> bool {
    // SAFETY: the owner keeps this process (or test thread) handle open until
    // the wait returns. A failed query cannot count as a confirmed exit.
    unsafe { WaitForSingleObject(handle.as_raw_handle(), millis) == WAIT_OBJECT_0 }
}

fn ready_for_panel<T: AsRawHandle>(retiring: &mut Vec<T>) -> io::Result<()> {
    retiring.retain(|child| !exited(child, 0));
    if retiring.is_empty() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "previous panel still exiting",
        ))
    }
}

fn retire(child: Child, role: Role, millis: u32) {
    // Closing her job requests termination. A stalled driver can still keep
    // the process alive. Keep its original handle: a PID can be reused.
    if !exited(&child, millis) && role == Role::Panel {
        RETIRING.with_borrow_mut(|pending| pending.push(child));
    }
}

pub(super) struct Worker {
    pub id: u64,
    pub state: State,
    pub hwnd: isize,
    pub awaiting_layout: Option<Instant>,
    pub layout_revision: u64,
    pub target: Option<Adapter>,
    pub started: Instant,
    child: Option<Child>,
    role: Role,
    commands: Arc<Outbox>,
    next_ping: Instant,
    pending: Option<(u64, Instant)>,
    _job: Job,
}

fn heartbeat(role: Role) -> Duration {
    Duration::from_secs(match role {
        Role::Panel => 2,
        Role::Resident => 3,
    })
}

impl Worker {
    pub fn start(
        base: &Path,
        role: Role,
        id: u64,
        target: Option<Adapter>,
        state: State,
        events: SyncSender<Message>,
    ) -> io::Result<Self> {
        let started = Instant::now();
        let name = match role {
            Role::Resident => "waku-resident.exe",
            Role::Panel => {
                RETIRING.with_borrow_mut(ready_for_panel)?;
                "waku-panel.exe"
            }
        };
        let mut command = Spawn::new(base.join(name));
        // Keep any override used by a developer's terminal out of both workers.
        command
            .current_dir(base)
            .creation_flags(CREATE_NO_WINDOW)
            .env_remove("WAKU_PANEL_ADAPTER")
            .env_remove("WAKU_PANEL_SURFACE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Retain GPUI's selected device, but avoid a redirected swap chain.
        // Present can stall on transparent windows on hybrid laptops.
        if role == Role::Panel {
            command.env("WAKU_PANEL_SURFACE", "layered");
        }
        if let Some((hi, lo)) = target {
            command.env("WAKU_PANEL_ADAPTER", format!("{hi}:{lo}"));
        }
        let mut child = command.spawn()?;
        let job = match Job::attach(&child) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                retire(child, role, 0);
                return Err(error);
            }
        };
        let mut input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        // Even a failure starting the second pipe must close the first and
        // put the process through the same retirement path as a live panel.
        let now = Instant::now();
        let worker = Self {
            id,
            child: Some(child),
            role,
            _job: job,
            commands: Arc::new(Outbox::default()),
            layout_revision: state.revision,
            state,
            hwnd: 0,
            started,
            awaiting_layout: Some(now),
            target,
            next_ping: now + heartbeat(role),
            pending: None,
        };
        let queue = worker.commands.clone();
        let notify = events.clone();
        thread::Builder::new()
            .name(format!("{role:?} scenes"))
            .spawn(move || {
                if pipe::hello(&mut input, role).is_ok() {
                    loop {
                        let cmd = queue.receive();
                        if pipe::send_command(&mut input, &cmd).is_err()
                            || matches!(cmd, Command::Quit)
                        {
                            break;
                        }
                    }
                }
                queue.stop();
                let _ = notify.send(Message::Lost(id));
            })?;
        thread::Builder::new()
            .name(format!("{role:?} input"))
            .spawn(move || {
                let mut reader = io::BufReader::new(output);
                while let Ok(event) = pipe::read_event(&mut reader) {
                    if events.send(Message::Response(id, event)).is_err() {
                        return;
                    }
                }
                let _ = events.send(Message::Lost(id));
            })?;
        if !worker
            .commands
            .send(Command::Update(Box::new(worker.state.clone())))
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(worker)
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().expect("live renderer").id()
    }

    pub fn update(&mut self, mut state: State, revision: &mut u64) -> bool {
        state.revision = self.state.revision;
        if self.state == state {
            return true;
        }
        if state.visible != self.state.visible || state.rect != self.state.rect {
            self.awaiting_layout.get_or_insert_with(Instant::now);
            self.layout_revision = *revision + 1;
        }
        *revision += 1;
        state.revision = *revision;
        if !self.commands.send(Command::Update(Box::new(state.clone()))) {
            return false;
        }
        self.state = state;
        true
    }

    pub fn send_key(&self, command: Command) {
        if self.hwnd != 0 && self.state.visible && self.state.taskbar {
            if matches!(command, Command::Keyboard(true))
                && self.validate(self.hwnd, Some(self.state.rect))
            {
                // SAFETY: the verified process handles her strip. Only Win+T
                // or Win+B may transfer focus, after the Windows key is up.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                        self.pid(),
                    );
                }
            }
            let _ = self.commands.send(command);
        }
    }

    pub fn pong(&mut self, token: u64) {
        if self.pending.is_some_and(|(expected, _)| token == expected) {
            self.pending = None;
        }
    }

    pub fn healthy(&mut self, now: Instant, role: Role, seq: &mut u64) -> bool {
        if self
            .awaiting_layout
            .is_some_and(|at| now.saturating_duration_since(at) > Duration::from_secs(5))
        {
            return false;
        }
        if !self.state.visible {
            self.pending = None;
            return true;
        }
        if let Some((_, sent)) = self.pending {
            return now.saturating_duration_since(sent) < Duration::from_secs(3);
        }
        if now >= self.next_ping {
            *seq += 1;
            self.pending = Some((*seq, now));
            self.next_ping = now + heartbeat(role);
            if !self.commands.send(Command::Ping(*seq)) {
                return false;
            }
        }
        true
    }

    pub fn validate(&self, hwnd: isize, bounds: Option<Rect>) -> bool {
        if hwnd == 0 || (self.hwnd != 0 && self.hwnd != hwnd) {
            return false;
        }
        let mut pid = 0;
        let mut rect = RECT::default();
        // SAFETY: a stale HWND simply fails. No operation is sent to an
        // unverified window, and only the exact child can claim the strip.
        unsafe {
            let window = hwnd as *mut _;
            if GetWindowThreadProcessId(window, &mut pid) == 0 || pid != self.pid() {
                return false;
            }
            let Some(expected) = bounds else { return true };
            // GPUI's popup has an invisible sizing frame. Only its client
            // pixels need to match the physical desktop rectangle.
            let mut origin = POINT::default();
            IsWindowVisible(window) != 0
                && IsIconic(window) == 0
                && GetClientRect(window, &mut rect) != 0
                && ClientToScreen(window, &mut origin) != 0
                && origin.x.abs_diff(expected.x) <= 2
                && origin.y.abs_diff(expected.y) <= 2
                && (rect.right - rect.left).abs_diff(expected.w) <= 2
                && (rect.bottom - rect.top).abs_diff(expected.h) <= 2
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(child) = self.child.take() {
            retire(child, self.role, 60);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn she_waits_for_both_retiring_handles_without_blocking_a_restart_attempt() {
        // Thread handles have the same signaled-on-exit semantics as processes.
        // No renderer, global state or window is needed for this check.
        let (first, a) = std::sync::mpsc::channel::<()>();
        let (second, b) = std::sync::mpsc::channel::<()>();
        let mut pending = vec![
            thread::spawn(move || a.recv()),
            thread::spawn(move || b.recv()),
        ];
        for _ in 0..3 {
            assert_eq!(
                ready_for_panel(&mut pending).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            assert_eq!(pending.len(), 2);
        }
        first.send(()).unwrap();
        assert!(exited(&pending[0], 5000));
        assert_eq!(
            ready_for_panel(&mut pending).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(pending.len(), 1);
        second.send(()).unwrap();
        assert!(exited(&pending[0], 5000));
        ready_for_panel(&mut pending).unwrap();
        assert!(pending.is_empty());
    }
}
