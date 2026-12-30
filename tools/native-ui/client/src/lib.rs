//! Anonymous, inherited pipes. The UI thread never waits for a slow parent.
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread,
};
pub use waku_desktop::hybrid::*;

#[derive(Clone)]
pub struct Client {
    sender: SyncSender<Event>,
    listening: Arc<AtomicBool>,
}

impl Client {
    pub fn open(role: Role) -> io::Result<(Self, State)> {
        let mut input = io::stdin().lock();
        pipe::accept(&mut input, role)?;
        let Command::Update(first) = pipe::read_command(&mut input)? else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing native UI scene",
            ));
        };
        let (sender, events) = sync_channel(32);
        thread::Builder::new()
            .name("UI replies".into())
            .spawn(move || {
                let mut out = io::stdout().lock();
                while let Ok(event) = events.recv() {
                    if pipe::send_event(&mut out, &event).is_err() {
                        break;
                    }
                }
            })?;
        Ok((
            Self {
                sender,
                listening: Arc::default(),
            },
            *first,
        ))
    }

    pub fn listen(
        &self,
        mut dispatch: impl FnMut(Command) -> bool + Send + 'static,
    ) -> io::Result<()> {
        if self.listening.swap(true, Ordering::AcqRel) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "already listening",
            ));
        }
        thread::Builder::new()
            .name("UI scenes".into())
            .spawn(move || {
                let mut input = io::stdin().lock();
                loop {
                    let cmd = pipe::read_command(&mut input).unwrap_or(Command::Quit);
                    let done = matches!(cmd, Command::Quit);
                    if !dispatch(cmd) || done {
                        break;
                    }
                }
            })?;
        Ok(())
    }

    pub fn send(&self, event: Event) -> bool {
        self.sender.try_send(event).is_ok()
    }
}

/// Display names for the session registry tags. Claude Code has no tag.
pub fn agent_name(tag: &str) -> &str {
    match tag {
        "" | "claude" => "Claude Code",
        "codex" => "Codex",
        "agy" => "Antigravity",
        "opencode" => "OpenCode",
        "zcode" => "ZCode",
        "dsh" => "DeepSeek Harness",
        "reasonix" => "Reasonix",
        tag => tag,
    }
}
