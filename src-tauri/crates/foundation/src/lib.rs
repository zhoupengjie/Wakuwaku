//! Time, named threads and lock ordering shared by all her services.
pub mod lock;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// A thread with a name, for whoever looks at her threads' CPU.
pub fn spawn_named<F: FnOnce() + Send + 'static>(name: &str, f: F) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new().name(name.to_string()).spawn(f).expect("a thread")
}

/// A process and its ancestors, identified by PID and start time.
pub type Chain = Vec<(u32, u64)>;
