// The desktop's widgets (the widget design of 2026-10-16, §7; desk.ts draws
// them): a window for each display that has some (desk-1, desk-2, ...:
// pet/desk.html), as big as the display, clear but for the widgets.
//
// Where it lies: over the wallpaper and the desktop's icons, under every
// other window, and still seen when the desktop is shown (Win+D). Not a
// child of the desktop's windows (Progman, or a WorkerW): a window of
// another process under them shares its input with Explorer's, and 24H2
// laid them out anew; a window of her own is kept right over the one that
// holds the icons instead (keep_low): placed after the window over that one
// whenever the window in front changes (a WinEvent hook, no polling). Shown
// the desktop, Windows puts that window over all the others: hers go right
// over it again, topmost if it is. It never takes the focus (not focusable:
// WS_EX_NOACTIVATE, nor in Alt+Tab), nor shows on the taskbar.
//
// Its clicks: through it but where a widget is. The page says where they
// are (desk_shapes: rounded rects, and an open menu); the pointer's own
// loop (loops.rs) asks poll() where the pointer is, and the window takes the
// mouse while it is on one, lets it through elsewhere; held during a press
// (desk_hold), so a drag keeps it anywhere. With Ctrl held, its bare desktop
// too (off Explorer's icons), for widgets to be picked with a rectangle.
//
// A widget dragged from her home's widget picker over a display: told to
// that display's page, its window made for it if there was none, and the
// desktop's windows raised over the others meanwhile ("A widget dragged
// from her home" below).
//
// Its glass: each display's own wallpaper (wallpaper.rs, as the strip's
// Mica takes it), told to its page when it changes (desk:paper; looked at
// as Windows says the picture or the displays changed, and every half
// minute for a slideshow); desk.ts blurs it and gives each widget its part.
//
// The layout is the settings' deskLayout (settings.rs is_desk_layout); a page
// keeps what it changed (desk_keep, merged with the rest), and her island's
// page puts widgets on and off the desktop (island-wmenu.ts placeWidget).
//
// Its state, by who has it. What is known of each window and what its page
// said of it (Desk) is published whole (DESKS): each change is made on a
// copy under the lock and the list put back, so the pointer's look reads
// it with one Arc taken, never waiting on a page's command (the main
// thread's) mid-change. What each page was told (Told) is kept apart, for
// those that tell it. Whether each window takes the mouse now, and whether
// a button was down at the last look, are the pointer's thread's alone
// (pointer.rs Catch), as is Ctrl at the last look.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use serde_json::{json, Value};
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::{screen::Area, Shared};
use crate::lock::Lock;
use waku_desktop::{bars::Mon, desk::*};

#[derive(Clone)]
struct Desk {
    label: String,
    key: String,
    mon: Mon,
    sf: f64,
    hwnd: isize,
    ready: bool,
    // Where its widgets are (the page's px: x, y, w, h, radius), and an
    // open menu among them.
    shapes: Vec<[f64; 5]>,
    menu: bool,
    held: bool,
    // Some of its widgets picked with Ctrl (desk_picked): a press off them
    // goes on to Explorer, and the page hears of it (desk:outside).
    picked: bool,
    // The desktop's icons on its display as its page last had them read
    // (desk_icons; its px), and when: Ctrl over one of them is Explorer's.
    icons: Vec<[f64; 4]>,
    icons_at: Option<std::time::Instant>,
    // Its work area (physical): the display less its taskbar's strip.
    work: Mon,
}

impl Desk {
    fn new(label: String, key: String, a: &Area) -> Desk {
        Desk { label, key, mon: a.mon, sf: a.sf, hwnd: 0, ready: false, shapes: Vec::new(), menu: false, held: false, picked: false, icons: Vec::new(), icons_at: None, work: (a.x, a.y, a.w, a.h) }
    }
}

// What each page was told, by its window's label.
#[derive(Default)]
struct Told {
    label: String,
    // Its state and its display's picture as last sent.
    sent: Value,
    paper: Value,
    // The entries it shows (refresh), and words not sent it while its
    // desktop was not seen (push_widgets).
    entries: Vec<Value>,
    stale: bool,
    // Whether its cards' plugin views may show, as its page was last told
    // (views; none told: they may).
    views_on: Option<bool>,
}

static DESKS: Lock<Option<Arc<Vec<Desk>>>> = Lock::ranked("desk::DESKS", crate::lock::LEAF, None);
static TOLD: Lock<Vec<Told>> = Lock::ranked("desk::TOLD", crate::lock::LEAF, Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

// The windows as last published: taken whole, read with no lock held.
fn desks() -> Arc<Vec<Desk>> {
    DESKS.lock().unwrap().clone().unwrap_or_default()
}

// A change to them: made on a copy (unless none is reading the last one),
// then published. Short, calling nothing out.
fn edit<R>(f: impl FnOnce(&mut Vec<Desk>) -> R) -> R {
    let mut slot = DESKS.lock().unwrap();
    f(Arc::make_mut(slot.get_or_insert_with(Default::default)))
}

// What a page was told, kept or changed; a page not known yet starts with nothing told.
fn told<R>(label: &str, f: impl FnOnce(&mut Told) -> R) -> R {
    let mut all = TOLD.lock().unwrap();
    let at = match all.iter().position(|t| t.label == label) {
        Some(at) => at,
        None => {
            all.push(Told { label: label.to_string(), ..Told::default() });
            all.len() - 1
        }
    };
    f(&mut all[at])
}
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

// The pointer this close to a widget (the page's px): looked at often.
const NEAR_PX: f64 = 40.0;

// Each display with what it shows, from the layout: its own, and on the
// main display those whose display is not there (deskgrid.ts shownHere);
// and one a widget is being dragged over from her home, though nothing is
// on it yet (Drag keep).
fn wanted(sh: &Shared) -> Vec<(Area, String, bool)> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let layout = sh.config().desk_layout.clone();
    let entries: &[Value] = layout.as_array().map_or(&[], Vec::as_slice);
    let held = DRAG.lock().unwrap().keep.clone();
    if entries.is_empty() && held.is_empty() {
        return Vec::new();
    }
    let screens = sh.screens();
    let keyed: Vec<(Area, String, bool)> = screens.areas.iter().map(|a| (*a, key_of(sh, a.mon), screens.primary.is_some_and(|p| p.mon == a.mon))).collect();
    let keys: Vec<&str> = keyed.iter().map(|(_, k, _)| k.as_str()).collect();
    keyed.iter().filter(|(_, key, primary)| held.contains(key) || entries.iter().any(|e| shown_on(e, key, *primary, &keys))).cloned().collect()
}

// Made or taken away as the layout and the displays say; each one told
// what it shows.
pub fn sync(sh: &Arc<Shared>) {
    let _ = SHARED.set(sh.clone());
    let want = wanted(sh);
    let (gone, made) = edit(|desks| {
        let mut gone = Vec::new();
        desks.retain(|d| {
            let keep = want.iter().any(|(a, key, _)| *key == d.key && a.mon == d.mon && a.sf == d.sf);
            if !keep {
                gone.push((d.label.clone(), d.hwnd));
            }
            keep
        });
        let mut made = Vec::new();
        for (a, key, _) in &want {
            if !desks.iter().any(|d| d.key == *key) {
                let label = format!("desk-{}", NEXT.fetch_add(1, Ordering::SeqCst));
                desks.push(Desk::new(label.clone(), key.clone(), a));
                made.push((label, *a));
            }
        }
        (gone, made)
    });
    // What was told a page whose window is gone, forgotten (one told of
    // just as it went, too).
    let live = desks();
    TOLD.lock().unwrap().retain(|t| live.iter().any(|d| d.label == t.label));
    for (label, _) in &gone {
        if let Some(win) = sh.app.get_webview_window(label) {
            let _ = win.destroy();
        }
        sh.log(&format!("desk: {label} gone"));
    }
    let none_left = edit(|desks| {
        for d in desks.iter_mut() {
            if let Some((a, _, _)) = want.iter().find(|(a, _, _)| a.mon == d.mon) {
                d.work = (a.x, a.y, a.w, a.h);
            }
        }
        desks.is_empty()
    });
    // None left: nothing of the desktop's runs (no thread, no hook, no timer).
    if none_left && !gone.is_empty() {
        imp::stop();
    }
    for (label, area) in made {
        create(sh, label, area);
    }
    refresh(sh);
}

// Each page told what it shows, when that changed: its display, her
// language, Windows' mode, the specifics, her home, her sheet, the layout.
pub fn refresh(sh: &Shared) {
    let ready: Vec<(String, String, Mon, f64)> = desks().iter().filter(|d| d.ready).map(|d| (d.label.clone(), d.key.clone(), d.mon, d.sf)).collect();
    if ready.is_empty() {
        return;
    }
    let screens = sh.screens();
    let keys: Vec<String> = screens.areas.iter().map(|a| key_of(sh, a.mon)).collect();
    let layout = sh.config().desk_layout.clone();
    let (light, accent) = look_now();
    let sprite = sprite_url(sh);
    for (label, key, mon, sf) in ready {
        let area = screens.areas.iter().find(|a| a.mon == mon).copied();
        let work = area.map_or(json!([0, 0, mon.2 as f64 / sf, mon.3 as f64 / sf]), |a| json!([(a.x - mon.0) as f64 / sf, (a.y - mon.1) as f64 / sf, a.w as f64 / sf, a.h as f64 / sf]));
        let state = json!({
            "key": key,
            "primary": screens.primary.is_some_and(|p| p.mon == mon),
            "keys": keys,
            "sf": sf,
            "size": [mon.2 as f64 / sf, mon.3 as f64 / sf],
            "work": work,
            "lang": sh.lang(),
            "light": light,
            // Windows' accent, as taskbar:look has it (what is picked with
            // Ctrl, the rectangle: desk.ts).
            "accent": accent,
            "detailed": sh.config().details,
            "home": sh.home(),
            // What the taskbar shows while it is her home (a board's Add says where each one is).
            "bar": if sh.home() == "taskbar" { sh.config().taskbar_layout.clone() } else { Value::Null },
            "sprite": sprite,
            "layout": if layout.is_array() { layout.clone() } else { json!([]) },
        });
        let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        let primary = screens.primary.is_some_and(|p| p.mon == mon);
        let here: Vec<Value> = layout.as_array().into_iter().flatten().filter(|e| shown_on(e, &key, primary, &key_refs)).cloned().collect();
        let changed = told(&label, |t| {
            t.entries = here;
            let changed = t.sent != state;
            if changed {
                t.sent = state.clone();
            }
            changed
        });
        if changed {
            emit(sh, &label, "desk:state", state);
        }
    }
}

// Her sheet, for today's glyph (her face).
fn sprite_url(sh: &Shared) -> Value {
    let id = sh.config().pet.clone();
    let id = id.as_str().unwrap_or("");
    crate::data::pets(&sh.dir).iter().find(|p| p.id == id).map_or(Value::Null, |p| json!(p.url()))
}

// Windows' mode and accent ({ base, light, dark }, or null), as last read
// (read again as Windows says its colours changed).
static LOOK: Lock<Option<(bool, Value)>> = Lock::new("desk::LOOK", None);
fn look_now() -> (bool, Value) {
    LOOK.lock().unwrap().get_or_insert_with(look_read).clone()
}
fn look_read() -> (bool, Value) {
    let (light, accent) = crate::wallpaper::look();
    (light, accent.map_or(Value::Null, |a| json!({ "base": a.base, "light": a.light, "dark": a.dark })))
}

// The widgets' words, to the pages (with the island's, shared.rs redraw_widgets):
// not to one whose display's desktop nobody sees (a window maximized or full
// screen over it: the design session, 2026-10-16), which is told them once
// it is seen again (catch_up).
pub fn push_widgets(sh: &Shared) {
    let desks: Vec<(String, Mon)> = desks().iter().filter(|d| d.ready).map(|d| (d.label.clone(), d.mon)).collect();
    if desks.is_empty() {
        return;
    }
    count(&PUSHES);
    let mut widgets = None;
    let mut waits = false;
    for (label, mon) in desks {
        let seen = seen_now(sh, mon);
        let was_stale = told(&label, |t| std::mem::replace(&mut t.stale, !seen));
        waits |= !seen && !was_stale;
        if seen {
            count(&SENT);
            let w = widgets.get_or_insert_with(|| json!({ "widgets": sh.widgets_said() }));
            emit(sh, &label, "desk:widgets", w.clone());
        }
    }
    if waits {
        imp::arm_stale();
    }
    views(sh);
}

// Those not told while unseen, told now if they are seen again; the
// monitor woken to read for them at once. Looked at as the window in front
// changes, one is minimized or restored, and every ten seconds while one
// waits.
#[cfg(windows)]
pub fn catch_up(sh: &Shared) {
    *SEEN.lock().unwrap() = None;
    let stale: Vec<Mon> = desks().iter().filter(|d| d.ready && told(&d.label, |t| t.stale)).map(|d| d.mon).collect();
    if stale.iter().any(|&mon| seen_now(sh, mon)) {
        push_widgets(sh);
        crate::loops::wake_monitor();
    } else {
        views(sh);
    }
}

// Whether each page's cards may show their plugins' views (tier 2,
// src/pet/views.ts), told as it changes (desk:views { on }): not while
// nobody is about, nor while its desktop is not seen (as its words are not
// sent then: push_widgets), nor while the island's watchdog has them taken
// away (addons/ pause_views). Looked at only while a plugin with a view
// runs: with none, nothing is.
pub fn views(sh: &Shared) {
    if !crate::addons::views_running() {
        return;
    }
    let desks: Vec<(String, Mon)> = desks().iter().filter(|d| d.ready).map(|d| (d.label.clone(), d.mon)).collect();
    let away = sh.is_quiet() || crate::addons::views_paused();
    for (label, mon) in desks {
        let on = !away && seen_now(sh, mon);
        let was = told(&label, |t| t.views_on.replace(on).unwrap_or(true));
        if on != was {
            emit(sh, &label, "desk:views", json!({ "on": on }));
        }
    }
}

// The pages' open menus closed, those picked with Ctrl let go (another
// window came to the front: a press on it, or on the desktop's own).
#[cfg(windows)]
fn close_menus(sh: &Shared) {
    let open: Vec<String> = desks().iter().filter(|d| d.menu || d.picked).map(|d| d.label.clone()).collect();
    for label in open {
        emit(sh, &label, "desk:outside", Value::Null);
    }
}

#[cfg(any(windows, test))]
fn any_stale() -> bool {
    TOLD.lock().unwrap().iter().any(|t| t.stale)
}

pub fn any() -> bool {
    !desks().is_empty()
}

// Whether a display's desktop shows a widget where somebody can see it.
// big: medium or large only (the monitor's card's readings, its graphics
// card and drives, are shown there: read only then).
fn seen_with(sh: &Shared, id: &str, big: bool) -> bool {
    let owner = crate::plugins::owner_of(id);
    let owner = owner.as_deref();
    let desks: Vec<(Mon, bool)> = desks().iter().filter(|d| d.ready).map(|d| (d.mon, told(&d.label, |t| t.entries.iter().any(|e| entry_shows_at(e, id, owner, big))))).collect();
    desks.into_iter().any(|(mon, has)| has && seen_now(sh, mon))
}

pub fn seen(sh: &Shared, id: &str) -> bool {
    seen_with(sh, id, false)
}

// The monitor on the desktop medium or large, where it is seen: its card's
// readings (the graphics card, the drives) read, at the monitor's pace;
// not while a window covers that desktop, nor while nobody is about.
pub fn shows_more(sh: &Shared, id: &str) -> bool {
    seen_with(sh, id, true)
}

// Each display's desktop seen or not: nothing maximized or full screen over
// it, or the desktop brought over the windows (Win+D). Looked at once a
// second at most (a window list: some 400 windows, a fraction of a ms).
static SEEN: Lock<Option<(std::time::Instant, Vec<(Mon, bool)>)>> = Lock::new("desk::SEEN", None);
fn seen_now(sh: &Shared, mon: Mon) -> bool {
    if let Some((at, list)) = SEEN.lock().unwrap().as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(1) {
            if let Some((_, s)) = list.iter().find(|(m, _)| *m == mon) {
                return *s;
            }
        }
    }
    count(&LOOKS);
    let own = sh.own_windows();
    let shown = imp::desktop_shown(&own);
    let full = crate::fullscreen::covering(&own).flatten();
    let mons: Vec<Mon> = desks().iter().map(|d| d.mon).collect();
    let list: Vec<(Mon, bool)> = mons.into_iter().map(|m| (m, shown || !(full == Some(m) || crate::tasks::maximized_on(m)))).collect();
    let s = list.iter().find(|(m, _)| *m == mon).map_or(true, |(_, s)| *s);
    *SEEN.lock().unwrap() = Some((std::time::Instant::now(), list));
    s
}

fn create(sh: &Arc<Shared>, label: String, area: Area) {
    let sh = sh.clone();
    std::thread::spawn(move || {
        let rect = window_rect(area.mon);
        crate::main_wait::check("building a window");
        let built = WebviewWindowBuilder::new(&sh.app, &label, WebviewUrl::App("pet/desk.html".into()))
            .title("wakuwaku desk")
            .inner_size(rect.2 as f64 / area.sf, rect.3 as f64 / area.sf)
            .additional_browser_args(crate::webview::browser_args(&sh))
            .data_directory(crate::webview::webview_dir(&sh))
            .transparent(true)
            .decorations(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .shadow(false)
            .focusable(false)
            .focused(false)
            .visible(false)
            .build();
        let win = match built {
            Ok(win) => win,
            Err(err) => return sh.log(&format!("desk: {label} not made: {err}")),
        };
        #[cfg(windows)]
        let hwnd = crate::main_wait::hwnd(&win).unwrap_or(0);
        #[cfg(target_os = "macos")]
        let hwnd = win.ns_window().map(|p| p as isize).unwrap_or(0);
        #[cfg(not(any(windows, target_os = "macos")))]
        let hwnd = 0;
        crate::tasks::no_transitions(hwnd);
        sh.own_window(&win);
        // Its cards' plugin views kept to their own page (addons/ guard_frames).
        crate::addons::guard_frames(&sh, &win, false);
        lay(&win, rect);
        let _ = win.set_ignore_cursor_events(true);
        let gone = edit(|desks| match desks.iter_mut().find(|d| d.label == label) {
            Some(d) => {
                d.hwnd = hwnd;
                false
            }
            None => true,
        });
        if gone {
            let _ = win.destroy();
            return;
        }
        // Shown without taking the focus from anything (imp::show_quiet), on
        // its own thread after what tao was asked above (set there in turn:
        // shown before, tao's style for the clicks hid it again), then put low.
        #[cfg(windows)]
        let _ = sh.app.run_on_main_thread(move || imp::show_quiet(hwnd));
        #[cfg(target_os = "macos")]
        let _ = sh.app.run_on_main_thread(move || imp::show_quiet(hwnd));
        #[cfg(not(any(windows, target_os = "macos")))]
        sh.show_window(&win);
        #[cfg(windows)]
        imp::start(native_hooks());
        imp::keep_all_low();
        sh.log(&format!("desk: {label} on {:?} at {}%", area.mon, (area.sf * 100.0).round()));
    });
}

// As bars.rs lays its strips: the place, then the size, then the place again.
fn lay(win: &WebviewWindow, rect: Mon) {
    let _ = win.set_position(PhysicalPosition::new(rect.0, rect.1));
    let _ = win.set_size(PhysicalSize::new(rect.2.max(1) as u32, rect.3.max(1) as u32));
    let _ = win.set_position(PhysicalPosition::new(rect.0, rect.1));
}

// Its parts, each in a file of its own; named here for the others (each
// has `use super::*`) and, the commands and what other modules call, for
// the crate.
mod commands;
mod counts;
mod displays;
mod drag;
mod pointer;
pub use commands::*;
pub use counts::*;
pub use displays::*;
pub use drag::*;
pub use pointer::*;

use waku_shell::desk as imp;

#[cfg(windows)]
fn native_hooks() -> imp::Hooks {
    imp::Hooks {
        windows: || {
            let mine = desks().iter().map(|d| d.hwnd).filter(|&h| h != 0).collect();
            let raised = RAISED.load(Ordering::SeqCst).then(|| SHARED.get().map_or(0, |sh| crate::island::hwnd(sh)));
            (mine, raised)
        },
        log: |line| {
            if let Some(sh) = SHARED.get() { sh.log(line); }
        },
        placed: || count(&PLACED),
        close_menus: || {
            if let Some(sh) = SHARED.get() { close_menus(sh); }
        },
        catch_up: || {
            if let Some(sh) = SHARED.get() { catch_up(sh); }
        },
        is_quiet: || SHARED.get().is_some_and(|sh| sh.is_quiet()),
        any_stale,
        sync: || {
            if let Some(sh) = SHARED.get() { sync(sh); }
        },
        look_again,
        wake_pointer: crate::loops::wake_pointer,
        trace_main: || {
            if let Some(sh) = SHARED.get() { trace_main(sh); }
        },
        message: || count(&THREAD_MSGS),
        traced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No desktop widget: no window, nothing waiting, no timer to arm; the
    // pointer's look and the widgets' push turn back at once.
    #[test]
    fn with_no_desktop_widget_nothing_runs() {
        assert!(desks().is_empty());
        assert!(!any());
        assert!(!any_stale());
        assert!(!looks_wanted(false, 0));
        assert!(!looks_wanted(true, 2));
        assert!(looks_wanted(false, 1));
    }

    // Without a device name, the rect's own key, the same as ever.
    #[test]
    fn a_display_without_a_name_is_keyed_by_its_rect() {
        assert_eq!(key_for(None, (2560, 0, 1920, 1080)), short_key("1920x1080@2560,0"));
        assert_eq!(key_for(None, (-1920, 0, 1920, 1080)), short_key("1920x1080@-1920,0"));
    }

    // On a desktop: each display's own name, the same twice.
    #[test]
    fn this_computers_displays_have_names() {
        let Some(id) = imp::device_of(r"\\.\DISPLAY1") else { return };
        println!("{id}");
        assert!(!id.is_empty());
        assert_eq!(imp::device_of(r"\\.\DISPLAY1"), Some(id));
    }
}
