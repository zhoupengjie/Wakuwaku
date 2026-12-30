//! One length-prefixed value per message, over inherited handles only.
use super::{Command, Event, Role};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};

const VERSION: u16 = 1;
const MAX_STATE: usize = 4 * 1024 * 1024;
const MAX_EVENT: usize = 16 * 1024;

#[derive(Serialize, Deserialize)]
struct Hello {
    version: u16,
    role: Role,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid native UI message")
}

fn write(mut out: impl Write, value: &impl Serialize, max: usize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > max {
        return Err(invalid());
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()
}

fn read<T: DeserializeOwned>(mut src: impl Read, max: usize) -> io::Result<T> {
    let mut len = [0; 4];
    src.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len == 0 || len > max {
        return Err(invalid());
    }
    let mut bytes = vec![0; len];
    src.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn hello(out: impl Write, role: Role) -> io::Result<()> {
    write(
        out,
        &Hello {
            version: VERSION,
            role,
        },
        MAX_EVENT,
    )
}

pub fn accept(src: impl Read, expected: Role) -> io::Result<()> {
    let hello: Hello = read(src, MAX_EVENT)?;
    if hello.role != expected || hello.version != VERSION {
        return Err(invalid());
    }
    Ok(())
}

pub fn send_command(out: impl Write, cmd: &Command) -> io::Result<()> {
    write(out, cmd, MAX_STATE)
}

pub fn read_command(src: impl Read) -> io::Result<Command> {
    read(src, MAX_STATE)
}

pub fn send_event(out: impl Write, event: &Event) -> io::Result<()> {
    write(out, event, MAX_EVENT)
}

pub fn read_event(src: impl Read) -> io::Result<Event> {
    read(src, MAX_EVENT)
}
