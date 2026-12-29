use serde_json::Value;
use waku_shell::pins::{key_of, merge, read};
pub use waku_shell::pins::of_file;

// Once (taskbarPinsImported): hers seeded from Windows' pins, those she
// kept before after them; what was taken and what was left out, in the log.
pub fn take_from_windows(sh: &std::sync::Arc<crate::Shared>) {
    let (windows, notes) = read();
    let mine = sh.config().taskbar_pinned.as_array().cloned().unwrap_or_default();
    let all = merge(windows.clone(), &mine);
    let from_windows: Vec<String> = windows.iter().map(key_of).collect();
    // Their names marked as the person's: a crash report leaves them out (crash.rs).
    let names = |pins: Vec<&Value>| pins.iter().map(|p| crate::crash::private(p["name"].as_str().unwrap_or("?"))).collect::<Vec<_>>().join(", ");
    let (theirs, hers): (Vec<&Value>, Vec<&Value>) = all.iter().partition(|p| from_windows.contains(&key_of(p)));
    sh.log(&format!("taskbar: Windows' pins taken: {}; hers kept after them: {}", names(theirs), names(hers)));
    for why in notes {
        sh.log(&format!("taskbar: a pin of Windows' left out: {why}"));
    }
    sh.change(serde_json::json!({ "taskbarPinned": all, "taskbarPinsImported": true }));
}
