// Windows' own keys for its taskbar, taken while hers holds the strip
// (zhoupengjie/Wakuwaku#36). Windows' taskbar is put away but still runs,
// and these went to it: Win+1…9 and Win+0 (the tenth) opened the program in
// that place by its own order, which is not hers (another program than the
// one there on her strip); Win+T and Win+B put the keyboard on its buttons
// and its tray, unseen, and what was typed after went to them. Now:
//   - Win+digit: the program in that place on her strip, in her order (as
//     island-glide.ts orderedApps lays them out): started when it does not run;
//     one window to the front, or minimized when it is in front; several,
//     the one last in front, then the next of them at each press, as
//     Windows 11 does. Win+Shift+digit another of it, Win+Ctrl+Shift+digit
//     another as administrator, Win+Ctrl+digit its window last in front.
//     Win+Alt+digit would open its jump list: there is none on her taskbar
//     yet, so it does nothing (and does not reach Windows' either).
//   - Win+T (Win+Shift+T from the last) the keyboard on her programs'
//     buttons, Win+B on her tray (island.ts: the arrows, Enter, Esc).
// Everything else with Win (Win+D, Win+E, Win+Shift+S, Win+Space…) is
// Windows' as ever, and Win itself is never taken.
//
// A low-level keyboard hook (WH_KEYBOARD_LL) on a thread of its own that
// does nothing else: Windows hands it every key on the machine and waits
// for its answer, and drops a hook that answers later than
// LowLevelHooksTimeout without a word. So the hook only looks (the keys
// held with Win, by GetAsyncKeyState), takes a key of ours, and posts what
// to do to another thread (the keys' work), which may take its time (a
// window coming up, a program starting). Should a key reach the hook late,
// or its thread be held up, the hook is put in again and the log says so.
//
// Win let go with nothing else seen since it went down opens Start: a key
// of ours taken is never seen. So with it an unassigned key (0xE8, down and
// up) is sent at once, from inside the hook, before Win comes up; as
// AutoHotkey's menu mask key (vkE8, its default) and PowerToys' dummy key
// do. It also keeps a held Alt from opening the menu bar of the window in
// front. Sent marked as ours, so the hook lets it by.
//
// Only while her taskbar holds the strip (taskbar/win/hold.rs take, give_back): with
// her island at the top of the screen, or the taskbar given back, the keys
// are Windows' own. A window run as administrator in front does not show
// its keys to a hook of a program that is not (UIPI): there they still go
// to Windows' taskbar.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod imp {
    use crate::lock::Lock;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, Ordering};
    use std::sync::{Arc};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tauri::{Emitter, Manager};

    use waku_desktop::winkeys::{decide, decode, encode, masks, ordered, said, target, watched, Act, How, Mods, Target, Verdict};
    use crate::{tasks, Shared};
    use crate::win32::{Hwnd, Input, InputUnion, KeybdInput, Msg, CallNextHookEx, EnumWindows, GetAsyncKeyState, GetCurrentThreadId, GetMessageW, GetModuleHandleW, GetTickCount, KillTimer, PeekMessageW, PostThreadMessageW, SendInput, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx};

    #[repr(C)]
    struct KbdLl {
        vk: u32,
        scan: u32,
        flags: u32,
        time: u32,
        extra: usize,
    }

    const WH_KEYBOARD_LL: i32 = 13;
    const HC_ACTION: i32 = 0;
    const LLKHF_UP: u32 = 0x80;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_LWIN: i32 = 0x5B;
    const VK_RWIN: i32 = 0x5C;
    // Unassigned: no program takes it for anything (AutoHotkey's menu mask key).
    const VK_MASK: u16 = 0xE8;
    const KEYEVENTF_KEYUP: u32 = 0x2;
    // On the keys this sends, so the hook knows them for its own: "WAKU".
    const MARK: usize = 0x5741_4B55;
    const WM_QUIT: u32 = 0x0012;
    const WM_TIMER: u32 = 0x0113;
    // To the work's thread: an act (wParam, encode). To the hook's: a key
    // reached it this late (wParam, ms).
    const WM_ACT: u32 = 0x8001;
    const WM_LATE: u32 = 0x8002;
    // To the work's thread: Win let go; the page's Win pressed (pause).
    const WM_WIN_UP: u32 = 0x8003;
    const WM_PAUSE: u32 = 0x8004;
    const PM_NOREMOVE: u32 = 0;
    // A key this late into the hook, or the hook this long on it: Windows
    // may have given up waiting (LowLevelHooksTimeout, 300 ms to 1 s) and
    // taken the hook away. The hook's thread looked at this often, to tell
    // whether it was held up.
    const LATE_MS: u32 = 200;
    const LOOK_MS: u32 = 5000;

    // The hook, and the two threads' ids (their message queues) and handles.
    static HOOK: AtomicIsize = AtomicIsize::new(0);
    static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
    static WORK_THREAD: AtomicU32 = AtomicU32::new(0);
    static THREADS: Lock<Option<(JoinHandle<()>, JoinHandle<()>)>> = Lock::new("winkeys::THREADS", None);
    // Our keys held down after their press was taken (decide), on the hook's thread alone.
    static HELD: AtomicU16 = AtomicU16::new(0);
    // A late key told already (one is enough until the hook is in again).
    static LATE_TOLD: AtomicBool = AtomicBool::new(false);
    // Only ever cloned out (log), so taken inside any lock, nothing inside it.
    static SH: Lock<Option<Arc<Shared>>> = Lock::ranked("winkeys::SH", crate::lock::LEAF, None);

    fn log(line: &str) {
        // Cloned out first: an if let's condition would hold SH over the log's own locks.
        let sh = SH.lock().unwrap().clone();
        if let Some(sh) = sh {
            sh.log(&format!("winkeys: {line}"));
        }
    }

    fn down(vk: i32) -> bool {
        // SAFETY: a plain query; the high bit is the key's state now.
        unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
    }

    // In every key's way through Windows: as quick as can be, nothing waited
    // on but the mask key's own way through the hooks.
    extern "system" fn key_hook(code: i32, wparam: usize, lparam: isize) -> isize {
        if code == HC_ACTION {
            // SAFETY: Windows hands a KBDLLHOOKSTRUCT with HC_ACTION.
            let k = unsafe { &*(lparam as *const KbdLl) };
            if k.extra != MARK && watched(k.vk) {
                let m = Mods { win: down(VK_LWIN) || down(VK_RWIN), shift: down(VK_SHIFT), ctrl: down(VK_CONTROL), alt: down(VK_MENU) };
                let (verdict, held) = decide(k.vk, k.flags & LLKHF_UP != 0, m, HELD.load(Ordering::Relaxed));
                HELD.store(held, Ordering::Relaxed);
                if masks(verdict) {
                    mask_now();
                }
                if let Verdict::Act(act) = verdict {
                    // SAFETY: a posted message to our own thread, no pointers.
                    unsafe { PostThreadMessageW(WORK_THREAD.load(Ordering::Relaxed), WM_ACT, encode(act), 0) };
                }
                // Win let go: the keyboard waited for it (focus).
                if (k.vk == VK_LWIN as u32 || k.vk == VK_RWIN as u32) && k.flags & LLKHF_UP != 0 {
                    // SAFETY: as above.
                    unsafe { PostThreadMessageW(WORK_THREAD.load(Ordering::Relaxed), WM_WIN_UP, 0, 0) };
                }
                // Late in, or late out (the mask key held up by another's hook).
                // SAFETY: a plain read.
                let late = unsafe { GetTickCount() }.wrapping_sub(k.time);
                if late > LATE_MS && late < 60_000 && !LATE_TOLD.swap(true, Ordering::Relaxed) {
                    // SAFETY: a posted message to this thread's own queue.
                    unsafe { PostThreadMessageW(HOOK_THREAD.load(Ordering::Relaxed), WM_LATE, late as usize, 0) };
                }
                if verdict != Verdict::Pass {
                    return 1;
                }
            }
        }
        // SAFETY: passed on, as every hook must.
        unsafe { CallNextHookEx(0, code, wparam, lparam) }
    }

    // The unassigned key, down and up, before Win comes up: Start stays
    // closed. Sent from inside the hook, so it goes ahead of the keys still
    // to come (a program sending Win, the digit and Win's release all at
    // once too).
    fn mask_now() {
        let key = |up: bool| Input {
            kind: 1,
            u: InputUnion { ki: KeybdInput { vk: VK_MASK, scan: 0, flags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, extra: MARK } },
        };
        let inputs = [key(false), key(true)];
        // SAFETY: an array of INPUTs of the size passed.
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<Input>() as i32) };
    }

    fn install() -> isize {
        // SAFETY: a hook of our own, on this thread, which runs its loop.
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, key_hook, GetModuleHandleW(std::ptr::null()), 0) };
        HOOK.store(hook, Ordering::SeqCst);
        hook
    }

    // Put in again, should Windows have taken it away (it says nothing):
    // taken out first, which should fail for one it took.
    fn renew(why: &str) {
        let old = HOOK.swap(0, Ordering::SeqCst);
        // SAFETY: a hook of our own, put in on this thread.
        let was = if old == 0 {
            "it was not in"
        } else if unsafe { UnhookWindowsHookEx(old) } != 0 {
            "it was still in"
        } else {
            "taking it out failed: Windows had taken it away"
        };
        let now = install();
        LATE_TOLD.store(false, Ordering::Relaxed);
        log(&format!("hook put in again ({why}): {was}; {}", if now != 0 { "in" } else { "could not be put in" }));
    }

    // The hook's thread: its loop, and nothing else.
    fn hook_loop(ready: std::sync::mpsc::Sender<bool>) {
        crate::power::thread_brisk();
        // SAFETY: a plain struct of numbers and a handle, all zero.
        let mut msg: Msg = unsafe { std::mem::zeroed() };
        // SAFETY: our own struct; the call makes this thread's message queue.
        unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
        // SAFETY: a plain call.
        HOOK_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
        HELD.store(0, Ordering::Relaxed);
        let _ = ready.send(install() != 0);
        // SAFETY: a timer of this thread's own (no window).
        let timer = unsafe { SetTimer(std::ptr::null_mut(), 0, LOOK_MS, std::ptr::null()) };
        let mut looked = Instant::now();
        // Put in again at most every ten seconds for late keys: a program
        // that sends keys with times of its own would have it done at each.
        let mut renewed: Option<Instant> = None;
        // SAFETY: our own struct, for this thread's loop.
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            match msg.message {
                WM_LATE if renewed.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) => LATE_TOLD.store(false, Ordering::Relaxed),
                WM_LATE => {
                    renewed = Some(Instant::now());
                    renew(&format!("a key reached it {} ms late", msg.wparam));
                }
                WM_TIMER => {
                    let gap = looked.elapsed();
                    looked = Instant::now();
                    if gap > Duration::from_millis(u64::from(LOOK_MS) + 1000) {
                        renewed = Some(Instant::now());
                        renew(&format!("its thread was held up: {} ms between looks", gap.as_millis()));
                    } else if HOOK.load(Ordering::SeqCst) == 0 {
                        renew("it was not in");
                    }
                }
                _ => {}
            }
        }
        // SAFETY: our own timer and hook, on this thread.
        unsafe {
            KillTimer(std::ptr::null_mut(), timer);
            let hook = HOOK.swap(0, Ordering::SeqCst);
            if hook != 0 {
                UnhookWindowsHookEx(hook);
            }
        }
        HOOK_THREAD.store(0, Ordering::SeqCst);
    }

    // The work's thread: each act in turn, as long as it takes.
    fn work_loop(sh: Arc<Shared>, ready: std::sync::mpsc::Sender<()>) {
        // SAFETY: as hook_loop: a zeroed struct, this thread's message queue, its id.
        let mut msg: Msg = unsafe { std::mem::zeroed() };
        unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
        WORK_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
        let _ = ready.send(());
        let mut waits = Waits::default();
        // SAFETY: our own struct, for this thread's loop.
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            match msg.message {
                WM_ACT => {
                    if let Some(act) = decode(msg.wparam) {
                        act_on(&sh, act, &mut waits);
                    }
                }
                WM_WIN_UP => win_up(&sh, &mut waits),
                WM_PAUSE => paused(&sh, &mut waits),
                _ => {}
            }
        }
        WORK_THREAD.store(0, Ordering::SeqCst);
    }

    // The keyboard and Win. While her own window has the keyboard, Windows
    // shows no key to this hook (it is in the process of a WebView2 that has
    // the focus: wudaming00/wh-keyboard-ll-chromium; tried 2026-10-14, the
    // hook put in again or not), and Win+T went to Windows' put-away
    // taskbar, the keyboard with it. So the keyboard is taken once Win is
    // let go (wanted): Win held, T pressed again goes on to the next button
    // as on Windows'. And Win pressed on her strip (the page tells it,
    // island.ts keysPause) gives the keyboard back for as long as Win is
    // held (paused), the page keeping its place: let go after a Win+T or
    // Win+B, taken again; after anything else (Win alone, Start opening;
    // Win+D, Win+digit) the keys on her strip are over.
    #[derive(Default)]
    struct Waits {
        wanted: bool,
        paused: bool,
    }

    fn island(sh: &Arc<Shared>) -> Option<tauri::WebviewWindow> {
        sh.app.get_webview_window("island")
    }

    fn win_up(sh: &Arc<Shared>, waits: &mut Waits) {
        if std::mem::take(&mut waits.wanted) {
            waits.paused = false;
            if let Some(win) = island(sh) {
                sh.set_keyboard(&win, true);
            }
        } else if std::mem::take(&mut waits.paused) {
            let _ = sh.app.emit_to("island", "taskbar:focus", json!({ "part": "end" }));
            log("Win let go with nothing of hers: the keys on her strip over");
        }
    }

    fn paused(sh: &Arc<Shared>, waits: &mut Waits) {
        let Some(win) = island(sh) else { return };
        waits.paused = true;
        sh.set_keyboard(&win, false);
        log("Win pressed on her strip: the keyboard given back while it is held");
        // Let go already (a quick press): no release will come by the hook.
        if !(down(VK_LWIN) || down(VK_RWIN)) {
            win_up(sh, waits);
        }
    }

    // The page's Win pressed while her window has the keyboard.
    pub fn pause() {
        let id = WORK_THREAD.load(Ordering::SeqCst);
        if id != 0 {
            // SAFETY: a posted message, no pointers.
            unsafe { PostThreadMessageW(id, WM_PAUSE, 0, 0) };
        }
    }

    // Her taskbar holds the strip: the keys hers (taskbar/win/hold.rs take).
    pub fn start(sh: &Arc<Shared>) {
        // Hers before THREADS is taken (the same Shared all along).
        *SH.lock().unwrap() = Some(sh.clone());
        let mut threads = THREADS.lock().unwrap();
        if threads.is_some() {
            return;
        }
        let (work_tx, work_rx) = std::sync::mpsc::channel();
        let work_sh = sh.clone();
        let work = crate::spawn_named("taskbar keys work", move || work_loop(work_sh, work_tx));
        let _ = work_rx.recv_timeout(Duration::from_secs(2));
        let (hook_tx, hook_rx) = std::sync::mpsc::channel();
        let hook = crate::spawn_named("taskbar keys hook", move || hook_loop(hook_tx));
        let put_in = hook_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        sh.log(&format!("winkeys: Win+1…9, Win+T, Win+B are hers: hook {}", if put_in { "in" } else { "could not be put in" }));
        *threads = Some((hook, work));
    }

    // The strip given back: the keys Windows' own again (taskbar/
    // give_back), its threads waited for two seconds at most.
    pub fn stop() {
        let Some((hook, work)) = THREADS.lock().unwrap().take() else { return };
        for id in [HOOK_THREAD.load(Ordering::SeqCst), WORK_THREAD.load(Ordering::SeqCst)] {
            if id != 0 {
                // SAFETY: a posted message, no pointers.
                unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
            }
        }
        let asked = Instant::now();
        while !(hook.is_finished() && work.is_finished()) && asked.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        log(&format!("the keys Windows' again: hook {}, work {}", if hook.is_finished() { "out" } else { "left" }, if work.is_finished() { "stopped" } else { "left" }));
    }

    extern "system" fn each(hwnd: Hwnd, param: isize) -> i32 {
        // SAFETY: param is the Vec stack() passed, alive for the enumeration.
        unsafe { (*(param as *mut Vec<isize>)).push(hwnd as isize) };
        1
    }

    // These windows as they lie, the one on top (last in front) first.
    fn stack(of: &[isize]) -> Vec<isize> {
        let mut all: Vec<isize> = Vec::new();
        // SAFETY: each() only pushes onto the Vec, which outlives the call.
        unsafe { EnumWindows(each, &mut all as *mut Vec<isize> as isize) };
        all.into_iter().filter(|h| of.contains(h)).collect()
    }

    fn act_on(sh: &Arc<Shared>, act: Act, waits: &mut Waits) {
        let key = said(act);
        match act {
            Act::Focus { tray, back } => waits.wanted = focus(sh, &key, tray, back),
            Act::App(slot, how) => {
                // Win+digit with the keys paused on her strip: they are over.
                if std::mem::take(&mut waits.paused) {
                    let _ = sh.app.emit_to("island", "taskbar:focus", json!({ "part": "end" }));
                }
                app(sh, &key, slot, how)
            }
        }
    }

    // The keyboard on her strip (island.ts keys): the page puts the ring on
    // the button at once; her window takes the keyboard once Win is let go
    // (win_up). True when it is to.
    fn focus(sh: &Arc<Shared>, key: &str, tray: bool, back: bool) -> bool {
        if sh.home() != "taskbar" || !crate::island::is_shown(sh) {
            log(&format!("{key}: her taskbar is not shown (full screen): nothing"));
            return false;
        }
        let _ = sh.app.emit_to("island", "taskbar:focus", json!({ "part": if tray { "tray" } else { "apps" }, "back": back }));
        log(&format!("{key}: the keyboard on her {}", if tray { "tray" } else { "programs' buttons" }));
        true
    }

    // The program in that place on her strip, as its button shows it now.
    fn app(sh: &Arc<Shared>, key: &str, slot: usize, how: How) {
        let all = crate::bars::for_main(sh, &crate::taskbar::windows_now());
        let order: Vec<String> = sh.config().taskbar_order.clone();
        let apps = ordered(&all, &order);
        let Some(app) = apps.get(slot) else {
            log(&format!("{key}: no program in that place ({} on her strip)", apps.len()));
            return;
        };
        let path = app["path"].as_str().unwrap_or_default().to_string();
        let id = app["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let name = app["name"].as_str().unwrap_or_default();
        let windows: Vec<isize> = app["windows"].as_array().into_iter().flatten().filter_map(|w| w["id"].as_i64()).map(|h| h as isize).collect();
        let front = tasks::front();
        let to = target(how, &windows, front, &stack(&windows));
        log(&format!("{key}: {name} ({} window(s)): {to:?}", windows.len()));
        match to {
            // Another of it, or as administrator (Win+Ctrl+Shift+digit), as
            // Ctrl, Shift and a press on its button start one (taskbar/
            // app: by the shortcut it was pinned from, Windows asking first).
            Target::Start => {
                crate::taskbar::app(sh, if how == How::Admin { "admin" } else { "launch" }, &path, id.as_deref());
            }
            // As a press on its button (Start, should it be open, closed
            // first); the next key waits for it to land, so a quick second
            // press goes on from the window it brought.
            Target::Toggle(h) | Target::Bring(h) => {
                crate::taskbar::taskbar_window(h as i64, "press".into());
                let asked = Instant::now();
                while tasks::front() == front && asked.elapsed() < Duration::from_millis(600) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            // Its window last in front is in front already (Ctrl). Or
            // Win+Alt+digit: its jump list (recent and pinned files, the
            // program's own tasks), as Windows' taskbar opens it above the
            // button, the keyboard in it. Her taskbar has none yet
            // (zhoupengjie/Wakuwaku#36, "jump lists"): taken all the same, so
            // Windows' own does not open another program's.
            Target::Nothing => {}
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::Arc;

    use crate::Shared;

    pub fn start(_sh: &Arc<Shared>) {}
    pub fn stop() {}
    pub fn pause() {}
}

pub use imp::{pause, start, stop};
