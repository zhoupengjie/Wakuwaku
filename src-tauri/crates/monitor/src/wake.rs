use crate::lock::Lock;

// The monitor's thread woken from its wait (setup): its settings changed
// (Shared::change), the quiet began or ended (Shared::check_quiet).
static MONITOR_WAKE: (Lock<bool>, std::sync::Condvar) = (Lock::new("monitor::MONITOR_WAKE", false), std::sync::Condvar::new());

pub fn wake_monitor() {
    let (woken, cv) = &MONITOR_WAKE;
    *woken.lock().unwrap() = true;
    cv.notify_one();
}

pub fn wait_monitor(wait: std::time::Duration) {
    let (woken, cv) = &MONITOR_WAKE;
    let guard = woken.lock().unwrap();
    let (mut guard, _) = guard.wait_timeout_while(cv, wait, |w| !*w).unwrap();
    *guard = false;
}
