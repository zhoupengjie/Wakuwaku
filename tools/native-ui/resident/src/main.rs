#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
//! Her resident strip and compact island draw only when input or the core wakes them.
#[cfg(windows)]
mod desktop;
#[cfg(any(test, windows))]
mod keyboard;
#[cfg(any(test, windows))]
mod layout;
#[cfg(windows)]
mod native;
#[cfg(any(test, windows))]
mod paint;
#[cfg(test)]
mod tests;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    desktop::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Wakuwaku's native resident currently requires Windows.");
}
