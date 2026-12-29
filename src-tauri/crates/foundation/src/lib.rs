//! Time, named threads and lock ordering shared by all her services.
pub mod geometry;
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

// Whether one version is newer than another: their numbers one by one (so
// 0.10.0 is after 0.9.0), a missing one 0; one with a part after "-" (a
// prerelease) before the same without.
pub fn newer(theirs: &str, ours: &str) -> bool {
    fn parts(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = match v.split_once('-') {
            Some((core, _)) => (core, true),
            None => (v, false),
        };
        (core.split('.').map(|n| n.trim().parse().unwrap_or(0)).collect(), pre)
    }
    let ((a, a_pre), (b, b_pre)) = (parts(theirs), parts(ours));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    !a_pre && b_pre
}

// Something of the person's in a log line (a program's name, say): ‹it›,
// kept in her log, taken out of a report whatever it is (redact.rs).
pub fn private(text: &str) -> String {
    format!("‹{}›", text.replace(['‹', '›'], ""))
}
