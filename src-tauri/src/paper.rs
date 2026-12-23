// The desktop's picture, set from the settings (settings.rs
// settings_wallpaper), as Settings → Personalization → Background sets it:
// one picture, or a folder's pictures in turn, and how the picture is laid
// on the display (fill, fit, stretch, tile, centre, span).
//
// The turns are Windows' own slideshow (IDesktopWallpaper's), so they go
// on with her not running, and the taskbar's Mica follows them as it
// follows any picture (wallpaper.rs reads it). One picture is set as
// Windows' classic call sets it (SPI_SETDESKWALLPAPER), which ends a
// slideshow; the folder, the laying and the turns through IDesktopWallpaper.
// The picture or the folder is picked in Windows' own file dialog
// (IFileOpenDialog).

// How a picture is laid, by DESKTOP_WALLPAPER_POSITION; and the slideshow's
// turns Windows offers, in ms (a minute to a day).
pub const POSITIONS: [&str; 6] = ["center", "tile", "stretch", "fit", "fill", "span"];
pub const EVERY: [u32; 6] = [60_000, 600_000, 1_800_000, 3_600_000, 21_600_000, 86_400_000];

#[cfg(windows)]
mod imp {
    use crate::lock::Lock;
    use std::ffi::c_void;

    use serde_json::{json, Value};

    use super::{EVERY, POSITIONS};
    use crate::win32::{Guid, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, SHCreateItemFromParsingName, SystemParametersInfoW};

    const CLSID_DESKTOP_WALLPAPER: Guid = Guid(0xC2CF_3110, 0x460E, 0x4FC1, [0xB9, 0xD0, 0x8A, 0x1C, 0x0C, 0x9C, 0xC4, 0xBD]);
    const IID_IDESKTOP_WALLPAPER: Guid = Guid(0xB92B_56A9, 0x8B55, 0x4E14, [0x9A, 0x89, 0x01, 0x99, 0xBB, 0xB6, 0xF9, 0x3B]);
    const CLSID_FILE_OPEN_DIALOG: Guid = Guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7]);
    const IID_FILE_OPEN_DIALOG: Guid = Guid(0xD57C_7288, 0xD4AD, 0x4768, [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60]);
    const IID_SHELL_ITEM: Guid = Guid(0x4382_6D1E, 0xE718, 0x42EE, [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE]);
    const IID_SHELL_ITEM_ARRAY: Guid = Guid(0xB63E_A76D, 0x1F85, 0x456F, [0xA1, 0x9C, 0x48, 0x15, 0x9E, 0xFA, 0x85, 0x8B]);
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_ALL: u32 = 0x17;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
    const SPI_SETDESKWALLPAPER: u32 = 0x0014;
    const SPIF_UPDATEINIFILE: u32 = 0x1;
    const SPIF_SENDCHANGE: u32 = 0x2;
    const DSS_SLIDESHOW: i32 = 0x2;
    const DSO_SHUFFLEIMAGES: u32 = 0x1;
    const DSD_BACKWARD: i32 = 1;
    const FOS_PICKFOLDERS: u32 = 0x20;
    const FOS_FORCEFILESYSTEM: u32 = 0x40;
    const FOS_FILEMUSTEXIST: u32 = 0x1000;

    // A COM object: its table of methods first.
    #[repr(C)]
    struct Obj {
        vtbl: *const usize,
    }

    // The methods asked of each, by their place in its table.
    // IDesktopWallpaper:
    const SET_WALLPAPER: usize = 3;
    const GET_WALLPAPER: usize = 4;
    const GET_MONITOR_DEVICE_PATH_AT: usize = 5;
    const GET_MONITOR_DEVICE_PATH_COUNT: usize = 6;
    const SET_POSITION: usize = 10;
    const GET_POSITION: usize = 11;
    const SET_SLIDESHOW: usize = 12;
    const GET_SLIDESHOW: usize = 13;
    const SET_SLIDESHOW_OPTIONS: usize = 14;
    const GET_SLIDESHOW_OPTIONS: usize = 15;
    const ADVANCE_SLIDESHOW: usize = 16;
    const GET_STATUS: usize = 17;
    // IShellItem, IShellItemArray:
    const ITEM_GET_DISPLAY_NAME: usize = 5;
    const ARRAY_GET_ITEM_AT: usize = 8;
    // IFileOpenDialog:
    const DIALOG_SHOW: usize = 3;
    const DIALOG_SET_FILE_TYPES: usize = 4;
    const DIALOG_SET_OPTIONS: usize = 9;
    const DIALOG_GET_OPTIONS: usize = 10;
    const DIALOG_SET_TITLE: usize = 17;
    const DIALOG_GET_RESULT: usize = 20;

    #[repr(C)]
    struct FilterSpec {
        name: *const u16,
        spec: *const u16,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateShellItemArrayFromShellItem(item: *mut Obj, iid: *const Guid, out: *mut *mut c_void) -> i32;
    }

    // An object's method by its place, as a function of the shape asked.
    // SAFETY (callers): the object is alive and has that method there.
    unsafe fn method<F: Copy>(obj: *mut Obj, at: usize) -> F {
        std::mem::transmute_copy(&*(*obj).vtbl.add(at))
    }

    unsafe fn release(obj: *mut Obj) {
        if !obj.is_null() {
            let f: extern "system" fn(*mut Obj) -> u32 = method(obj, 2);
            f(obj);
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    // A string Windows handed over (CoTaskMemAlloc'd), read and freed.
    unsafe fn take(p: *mut u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let n = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as *mut c_void);
        s
    }

    // COM on this thread for the call, left as found.
    fn with_com<T>(f: impl FnOnce() -> T) -> T {
        // SAFETY: balanced below when it took.
        let init = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        let out = f();
        if init >= 0 {
            // SAFETY: the initialization above undone.
            unsafe { CoUninitialize() };
        }
        out
    }

    // IDesktopWallpaper, released by the caller.
    unsafe fn wallpaper() -> Option<*mut Obj> {
        let mut w: *mut Obj = std::ptr::null_mut();
        let made = CoCreateInstance(&CLSID_DESKTOP_WALLPAPER, std::ptr::null_mut(), CLSCTX_ALL, &IID_IDESKTOP_WALLPAPER, &mut w as *mut *mut Obj as *mut *mut c_void);
        (made >= 0 && !w.is_null()).then_some(w)
    }

    // A shell item's file or folder path.
    unsafe fn path_of(item: *mut Obj) -> Option<String> {
        let mut name: *mut u16 = std::ptr::null_mut();
        let f: extern "system" fn(*mut Obj, u32, *mut *mut u16) -> i32 = method(item, ITEM_GET_DISPLAY_NAME);
        (f(item, SIGDN_FILESYSPATH, &mut name) >= 0).then(|| take(name)).filter(|p| !p.is_empty())
    }

    // The picture shown: every display's one. In a slideshow Windows tells
    // none for all at once (S_FALSE, an empty path), so the first display's
    // that tells one: read for all, a slideshow's pictures went unseen and
    // "previous" had none to go back to (2026-10-10).
    unsafe fn shown(w: *mut Obj) -> String {
        let get: extern "system" fn(*mut Obj, *const u16, *mut *mut u16) -> i32 = method(w, GET_WALLPAPER);
        let mut file: *mut u16 = std::ptr::null_mut();
        get(w, std::ptr::null(), &mut file);
        let file = take(file);
        if !file.is_empty() {
            return file;
        }
        let mut count = 0u32;
        let f: extern "system" fn(*mut Obj, *mut u32) -> i32 = method(w, GET_MONITOR_DEVICE_PATH_COUNT);
        f(w, &mut count);
        let at: extern "system" fn(*mut Obj, u32, *mut *mut u16) -> i32 = method(w, GET_MONITOR_DEVICE_PATH_AT);
        for i in 0..count {
            let mut id: *mut u16 = std::ptr::null_mut();
            if at(w, i, &mut id) < 0 || id.is_null() {
                continue;
            }
            let id = wide(&take(id));
            let mut file: *mut u16 = std::ptr::null_mut();
            get(w, id.as_ptr(), &mut file);
            let file = take(file);
            if !file.is_empty() {
                return file;
            }
        }
        String::new()
    }

    // What the calls did, for the log (settings.rs takes them after each).
    static NOTES: Lock<Vec<String>> = Lock::new("paper::NOTES", Vec::new());

    fn note(line: String) {
        NOTES.lock().unwrap().push(line);
    }

    pub fn notes() -> Vec<String> {
        std::mem::take(&mut *NOTES.lock().unwrap())
    }

    // A file's name, for the log.
    fn name(path: &str) -> &str {
        path.rsplit(['\\', '/']).next().unwrap_or(path)
    }

    // What the desktop shows: a slideshow or one picture, its file (the
    // slideshow's of the moment), the slideshow's folder, how it is laid,
    // the turns.
    #[derive(Clone)]
    struct State {
        slideshow: bool,
        file: String,
        folder: Option<String>,
        position: &'static str,
        every: u32,
        shuffle: bool,
    }

    // The desktop as read within the last second, for the settings'
    // snapshot (now): made up to four times a second while they are open,
    // and each read is six calls into Explorer's wallpaper object.
    static LATELY: Lock<Option<(std::time::Instant, Option<State>)>> = Lock::new("paper::LATELY", None);

    fn state_lately() -> Option<State> {
        let mut lately = LATELY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, s)) = lately.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(1) {
                return s.clone();
            }
        }
        let s = state();
        *lately = Some((std::time::Instant::now(), s.clone()));
        s
    }

    // The desktop as it was before each change made here, the latest last:
    // undo walks back through them. And the slideshow's pictures as seen,
    // for stepping back should Windows not.
    static BEFORE: Lock<Vec<State>> = Lock::new("paper::BEFORE", Vec::new());
    static SEEN: Lock<Vec<String>> = Lock::new("paper::SEEN", Vec::new());

    fn seen(file: &str) {
        let mut seen = SEEN.lock().unwrap();
        if !file.is_empty() && seen.last().map(String::as_str) != Some(file) {
            seen.push(file.to_string());
            if seen.len() > 50 {
                seen.remove(0);
            }
        }
    }

    // For the settings: the desktop now, and whether a change of ours can be
    // undone.
    pub fn now() -> Value {
        let Some(s) = state_lately() else { return Value::Null };
        if s.slideshow {
            seen(&s.file);
        }
        json!({
            "slideshow": s.slideshow,
            "file": s.file,
            "folder": s.folder,
            "position": s.position,
            "every": s.every,
            "shuffle": s.shuffle,
            "canUndo": !BEFORE.lock().unwrap().is_empty(),
        })
    }

    // The desktop as it is, kept before a change (picked, laid, stepped).
    pub fn remember() {
        if let Some(s) = state() {
            if s.slideshow {
                seen(&s.file);
            }
            let mut before = BEFORE.lock().unwrap();
            before.push(s);
            if before.len() > 20 {
                before.remove(0);
            }
        }
    }

    // Back to how it was before the last change made here: its picture, or
    // its folder's slideshow on the picture it showed then, laid as it was.
    // The slideshow set again with no step (a step showed another of its
    // pictures, and each undo seemed a new one at random, 2026-10-10), kept
    // as it is should it be that folder's already.
    pub fn undo() -> bool {
        let Some(s) = BEFORE.lock().unwrap().pop() else { return false };
        note(format!("undo: back to {} ({})", name(&s.file), if s.slideshow { "the slideshow" } else { "one picture" }));
        let back = match (s.slideshow, s.folder.as_deref()) {
            (true, Some(folder)) => {
                let turning = state().is_some_and(|n| n.slideshow && n.folder.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(folder)));
                let on = (turning || slideshow(folder, false)) && set_turns(Some(s.every), Some(s.shuffle));
                on && (s.file.is_empty() || show(&s.file, &s, "undo"))
            }
            _ => !s.file.is_empty() && set_picture(&s.file),
        };
        back && set_position(s.position)
    }

    // The picture shown once it is another than this one, waited for up to
    // so long (Windows changes it a moment after it is asked, with a fade).
    fn changes_from(was: &str, most_ms: u64) -> Option<String> {
        let asked = std::time::Instant::now();
        loop {
            if let Some(file) = state().map(|s| s.file).filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case(was)) {
                return Some(file);
            }
            if asked.elapsed() >= std::time::Duration::from_millis(most_ms) {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    // Whether this picture is shown, waited for up to so long.
    fn shows(file: &str, most_ms: u64) -> bool {
        let asked = std::time::Instant::now();
        loop {
            if state().is_some_and(|s| s.file.eq_ignore_ascii_case(file)) {
                return true;
            }
            if asked.elapsed() >= std::time::Duration::from_millis(most_ms) {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    // The slideshow's step either way: Windows' answer (an HRESULT).
    fn advance(direction: i32) -> i32 {
        // SAFETY: a COM object of our own, released.
        with_com(|| unsafe {
            let Some(w) = wallpaper() else { return E_FAIL };
            let f: extern "system" fn(*mut Obj, *const u16, i32) -> i32 = method(w, ADVANCE_SLIDESHOW);
            let hr = f(w, std::ptr::null(), direction);
            release(w);
            hr
        })
    }

    const E_FAIL: i32 = 0x8000_4005_u32 as i32;

    // The picture before this one in its folder by name (the slideshow's
    // order, unshuffled), the last before the first: for a step back with
    // none seen yet (her started since).
    fn before_in_folder(folder: &str, file: &str) -> Option<String> {
        const PICTURES: [&str; 14] = ["jpg", "jpeg", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "heic", "webp", "avif", "jxr", "wdp"];
        let mut all: Vec<String> = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| PICTURES.contains(&x.to_ascii_lowercase().as_str())))
            .filter_map(|p| p.to_str().map(str::to_string))
            .collect();
        all.sort_by_key(|p| p.to_lowercase());
        let at = all.iter().position(|p| p.eq_ignore_ascii_case(file))?;
        (all.len() > 1).then(|| all[(at + all.len() - 1) % all.len()].clone())
    }

    // The slideshow's picture before this one: Windows' own step back; should
    // it not take one (the same picture a moment after), the one seen before
    // this (the seen after it let go, so another step goes further back),
    // else the one before it in the folder; shown, the slideshow going on.
    pub fn previous() -> bool {
        let Some(now) = state() else {
            note("previous: the desktop not read".into());
            return false;
        };
        seen(&now.file);
        let hr = advance(DSD_BACKWARD);
        let stepped = if hr >= 0 { changes_from(&now.file, 1500) } else { None };
        note(format!("previous: from {}; Windows' step back {:#010x}, to {}", name(&now.file), hr as u32, stepped.as_deref().map_or("none", name)));
        if stepped.is_some() {
            return true;
        }
        let (earlier, count) = {
            let mut seen = SEEN.lock().unwrap();
            let count = seen.len();
            let at = seen.iter().rposition(|f| f.eq_ignore_ascii_case(&now.file)).filter(|&i| i > 0);
            let earlier = at.map(|i| {
                seen.truncate(i);
                seen[i - 1].clone()
            });
            (earlier, count)
        };
        let (earlier, from) = match earlier {
            Some(file) => (Some(file), "seen"),
            None => (now.folder.as_deref().and_then(|d| before_in_folder(d, &now.file)), "the folder"),
        };
        let Some(file) = earlier else {
            note(format!("previous: none before it ({count} seen, none in the folder)"));
            return false;
        };
        note(format!("previous: back to {} ({from}; {count} seen)", name(&file)));
        show(&file, &now, "previous")
    }

    // A picture shown now: Windows' call for it; should it not take (the
    // slideshow's own), the classic one, and the slideshow it ended on again
    // from there.
    fn show(file: &str, was: &State, why: &str) -> bool {
        // SAFETY: a COM object of our own, released; the path alive for the call.
        let hr = with_com(|| unsafe {
            let Some(w) = wallpaper() else { return E_FAIL };
            let put: extern "system" fn(*mut Obj, *const u16, *const u16) -> i32 = method(w, SET_WALLPAPER);
            let path = wide(file);
            let hr = put(w, std::ptr::null(), path.as_ptr());
            release(w);
            hr
        });
        let mut done = hr >= 0 && shows(file, 1500);
        note(format!("{why}: SetWallpaper {:#010x}, shown: {done}", hr as u32));
        if !done {
            let set = set_picture(file);
            done = set && shows(file, 1500);
            note(format!("{why}: SPI_SETDESKWALLPAPER {set}, shown: {done}"));
        }
        let ended = state().is_some_and(|s| !s.slideshow);
        if let (true, true, true, Some(folder)) = (done, was.slideshow, ended, was.folder.as_deref()) {
            let on = slideshow(folder, false) && set_turns(Some(was.every), Some(was.shuffle));
            note(format!("{why}: the slideshow ended; on again: {on}, the picture kept: {}", shows(file, 0)));
        }
        done
    }

    fn state() -> Option<State> {
        // SAFETY: COM objects of our own, released once read; each
        // out-parameter ours, of the size the call writes.
        with_com(|| unsafe {
            let w = wallpaper()?;
            let mut status = 0i32;
            let f: extern "system" fn(*mut Obj, *mut i32) -> i32 = method(w, GET_STATUS);
            f(w, &mut status);
            let mut position = 4i32;
            let f: extern "system" fn(*mut Obj, *mut i32) -> i32 = method(w, GET_POSITION);
            f(w, &mut position);
            let file = shown(w);
            let (mut options, mut tick) = (0u32, 0u32);
            let f: extern "system" fn(*mut Obj, *mut u32, *mut u32) -> i32 = method(w, GET_SLIDESHOW_OPTIONS);
            f(w, &mut options, &mut tick);
            let mut folder = None;
            let mut items: *mut Obj = std::ptr::null_mut();
            let f: extern "system" fn(*mut Obj, *mut *mut Obj) -> i32 = method(w, GET_SLIDESHOW);
            if f(w, &mut items) >= 0 && !items.is_null() {
                let mut item: *mut Obj = std::ptr::null_mut();
                let at: extern "system" fn(*mut Obj, u32, *mut *mut Obj) -> i32 = method(items, ARRAY_GET_ITEM_AT);
                if at(items, 0, &mut item) >= 0 && !item.is_null() {
                    folder = path_of(item);
                    release(item);
                }
                release(items);
            }
            release(w);
            Some(State {
                slideshow: status & DSS_SLIDESHOW != 0,
                file,
                folder,
                position: POSITIONS.get(position as usize).copied().unwrap_or("fill"),
                every: tick,
                shuffle: options & DSO_SHUFFLEIMAGES != 0,
            })
        })
    }

    // One picture, on every display; a slideshow ends.
    pub fn set_picture(path: &str) -> bool {
        let mut path = wide(path);
        // SAFETY: a path of our own, alive for the call.
        unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, path.as_mut_ptr() as *mut c_void, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) != 0 }
    }

    // A folder's pictures in turn (Windows' slideshow), from now: the first
    // of them at once (seen, once shown), every half hour should no turn be
    // set yet.
    pub fn set_folder(path: &str) -> bool {
        let was = state().map(|s| s.file).unwrap_or_default();
        let set = slideshow(path, true);
        if let Some(file) = set.then(|| changes_from(&was, 1500)).flatten() {
            seen(&file);
        }
        set
    }

    // The slideshow set to a folder; its next picture at once, or (back
    // from a step back) the one shown kept.
    fn slideshow(path: &str, advance: bool) -> bool {
        // SAFETY: COM objects of our own, released; the path alive for the calls.
        with_com(|| unsafe {
            let Some(w) = wallpaper() else { return false };
            let mut item: *mut Obj = std::ptr::null_mut();
            let mut items: *mut Obj = std::ptr::null_mut();
            let found = SHCreateItemFromParsingName(wide(path).as_ptr(), std::ptr::null_mut(), &IID_SHELL_ITEM, &mut item as *mut *mut Obj as *mut *mut c_void) >= 0 && !item.is_null();
            let listed = found && SHCreateShellItemArrayFromShellItem(item, &IID_SHELL_ITEM_ARRAY, &mut items as *mut *mut Obj as *mut *mut c_void) >= 0 && !items.is_null();
            let set = listed && {
                let f: extern "system" fn(*mut Obj, *mut Obj) -> i32 = method(w, SET_SLIDESHOW);
                f(w, items) >= 0
            };
            if set {
                let (mut options, mut tick) = (0u32, 0u32);
                let f: extern "system" fn(*mut Obj, *mut u32, *mut u32) -> i32 = method(w, GET_SLIDESHOW_OPTIONS);
                f(w, &mut options, &mut tick);
                if tick == 0 {
                    let f: extern "system" fn(*mut Obj, u32, u32) -> i32 = method(w, SET_SLIDESHOW_OPTIONS);
                    f(w, options, EVERY[2]);
                }
                if advance {
                    let f: extern "system" fn(*mut Obj, *const u16, i32) -> i32 = method(w, ADVANCE_SLIDESHOW);
                    f(w, std::ptr::null(), 0);
                }
            }
            release(items);
            release(item);
            release(w);
            set
        })
    }

    // How the picture is laid (one of POSITIONS).
    pub fn set_position(name: &str) -> bool {
        let Some(at) = POSITIONS.iter().position(|p| *p == name) else { return false };
        // SAFETY: a COM object of our own, released.
        with_com(|| unsafe {
            let Some(w) = wallpaper() else { return false };
            let f: extern "system" fn(*mut Obj, i32) -> i32 = method(w, SET_POSITION);
            let set = f(w, at as i32) >= 0;
            let mut path: *mut u16 = std::ptr::null_mut();
            // Laid anew at once, as Settings shows it: the picture set again.
            let get: extern "system" fn(*mut Obj, *const u16, *mut *mut u16) -> i32 = method(w, GET_WALLPAPER);
            get(w, std::ptr::null(), &mut path);
            let path = take(path);
            if set && !path.is_empty() {
                let put: extern "system" fn(*mut Obj, *const u16, *const u16) -> i32 = method(w, SET_WALLPAPER);
                put(w, std::ptr::null(), wide(&path).as_ptr());
            }
            release(w);
            set
        })
    }

    // The slideshow's turn (one of EVERY) and whether in no order.
    pub fn set_turns(every: Option<u32>, shuffle: Option<bool>) -> bool {
        // SAFETY: a COM object of our own, released.
        with_com(|| unsafe {
            let Some(w) = wallpaper() else { return false };
            let (mut options, mut tick) = (0u32, 0u32);
            let f: extern "system" fn(*mut Obj, *mut u32, *mut u32) -> i32 = method(w, GET_SLIDESHOW_OPTIONS);
            f(w, &mut options, &mut tick);
            if let Some(every) = every.filter(|e| EVERY.contains(e)) {
                tick = every;
            }
            if let Some(shuffle) = shuffle {
                options = if shuffle { options | DSO_SHUFFLEIMAGES } else { options & !DSO_SHUFFLEIMAGES };
            }
            let f: extern "system" fn(*mut Obj, u32, u32) -> i32 = method(w, SET_SLIDESHOW_OPTIONS);
            let set = f(w, options, tick) >= 0;
            release(w);
            set
        })
    }

    // The slideshow's next picture now.
    // Waited for until shown, and seen: a step back has it to go back to,
    // and the settings name it at once.
    pub fn next() -> bool {
        let was = state().map(|s| s.file).unwrap_or_default();
        seen(&was);
        let hr = advance(0);
        let now = if hr >= 0 { changes_from(&was, 2000) } else { None };
        note(format!("next: from {}; Windows' step {:#010x}, to {}", name(&was), hr as u32, now.as_deref().map_or("none yet", name)));
        if let Some(file) = &now {
            seen(file);
        }
        hr >= 0
    }

    // A picture, or a folder, picked in Windows' own file dialog over this
    // window; None when it was closed instead.
    pub fn pick(folder: bool, title: &str, pictures: &str, owner: isize) -> Option<String> {
        let types = (!folder).then_some((pictures, "*.jpg;*.jpeg;*.jfif;*.png;*.bmp;*.dib;*.gif;*.tif;*.tiff;*.heic;*.webp;*.avif;*.jxr;*.wdp"));
        pick_with(folder, title, types, owner)
    }

    // A file of the types given (their name, and a spec: "*.zip"), picked in
    // the same dialog (a plugin's package: addons/).
    pub fn pick_file(title: &str, name: &str, spec: &str, owner: isize) -> Option<String> {
        pick_with(false, title, Some((name, spec)), owner)
    }

    fn pick_with(folder: bool, title: &str, types: Option<(&str, &str)>, owner: isize) -> Option<String> {
        // SAFETY: COM objects of our own, released; the strings alive for the
        // calls; the dialog's own loop runs while it is open.
        with_com(|| unsafe {
            let mut dialog: *mut Obj = std::ptr::null_mut();
            if CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, std::ptr::null_mut(), CLSCTX_ALL, &IID_FILE_OPEN_DIALOG, &mut dialog as *mut *mut Obj as *mut *mut c_void) < 0 || dialog.is_null() {
                return None;
            }
            let mut options = 0u32;
            let get: extern "system" fn(*mut Obj, *mut u32) -> i32 = method(dialog, DIALOG_GET_OPTIONS);
            get(dialog, &mut options);
            let set: extern "system" fn(*mut Obj, u32) -> i32 = method(dialog, DIALOG_SET_OPTIONS);
            set(dialog, options | FOS_FORCEFILESYSTEM | if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST });
            let (name, spec) = types.map_or((Vec::new(), Vec::new()), |(n, s)| (wide(n), wide(s)));
            if types.is_some() {
                let types = [FilterSpec { name: name.as_ptr(), spec: spec.as_ptr() }];
                let f: extern "system" fn(*mut Obj, u32, *const FilterSpec) -> i32 = method(dialog, DIALOG_SET_FILE_TYPES);
                f(dialog, 1, types.as_ptr());
            }
            let title = wide(title);
            let f: extern "system" fn(*mut Obj, *const u16) -> i32 = method(dialog, DIALOG_SET_TITLE);
            f(dialog, title.as_ptr());
            let show: extern "system" fn(*mut Obj, isize) -> i32 = method(dialog, DIALOG_SHOW);
            let mut picked = None;
            if show(dialog, owner) >= 0 {
                let mut item: *mut Obj = std::ptr::null_mut();
                let f: extern "system" fn(*mut Obj, *mut *mut Obj) -> i32 = method(dialog, DIALOG_GET_RESULT);
                if f(dialog, &mut item) >= 0 && !item.is_null() {
                    picked = path_of(item);
                    release(item);
                }
            }
            release(dialog);
            picked
        })
    }
}

// A Mac's desktop picture: NSWorkspace's setDesktopImageURL:forScreen:options:
// on every screen, laid as Windows lays it (fill, fit, stretch, centre);
// the folder's pictures turned by a thread of hers every `every` ms while
// she runs, shuffled or in name order, as Windows' own slideshow would.
// What she keeps of it lives in paper.json in her data folder; the picture
// as it is is read from the desktop when nothing is kept yet.
#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Once};
    use std::time::{Duration, Instant};

    use serde_json::{json, Value};

    use super::{EVERY, POSITIONS};
    use crate::lock::Lock;

    const PICTURES: [&str; 14] = ["jpg", "jpeg", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "heic", "webp", "avif", "jxr", "wdp"];

    // One display's desktop picture as it is (or was): its NSScreenNumber
    // (CGDirectDisplayID), its file and its laying.
    #[derive(Clone, Default, Debug)]
    pub(super) struct Screen {
        pub(super) id: u32,
        pub(super) file: String,
        pub(super) position: String,
    }

    #[derive(Clone, Default)]
    struct State {
        slideshow: bool,
        file: String,
        folder: String,
        position: String,
        every: u32,
        shuffle: bool,
        // Each display's own paper before a change (remember), for undo: not
        // kept in paper.json, made anew for every change.
        screens: Vec<Screen>,
    }

    static STATE: Lock<Option<State>> = Lock::new("paper::STATE", None);
    static BEFORE: Lock<Vec<State>> = Lock::new("paper::BEFORE_MACOS", Vec::new());
    static NOTES: Lock<Vec<String>> = Lock::new("paper::NOTES_MACOS", Vec::new());
    static TURNING: AtomicBool = AtomicBool::new(false);
    static LAST_TURN: Lock<Option<Instant>> = Lock::new("paper::LAST_TURN", None);

    fn note(line: String) {
        let mut notes = NOTES.lock().unwrap();
        notes.push(line);
        if notes.len() > 20 {
            notes.remove(0);
        }
    }

    pub fn notes() -> Vec<String> {
        NOTES.lock().unwrap().drain(..).collect()
    }

    fn state_path() -> PathBuf {
        crate::data::folder().join("paper.json")
    }

    // On the main thread: AppKit's own calls (NSWorkspace, NSOpenPanel) run
    // there; from the main thread they run as they are. The closure may
    // carry CF objects: dispatch_sync waits for the block, so they are
    // touched on one thread at a time.
    // In a test (cargo test's main thread does not serve the main queue) the
    // AppKit calls run on the test's own thread while this is true.
    #[cfg(test)]
    thread_local! {
        static DIRECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[cfg(test)]
    pub(super) fn direct<R>(f: impl FnOnce() -> R) -> R {
        DIRECT.with(|d| d.set(true));
        let got = f();
        DIRECT.with(|d| d.set(false));
        got
    }

    fn on_main<R: 'static>(f: impl FnOnce() -> R + 'static) -> Option<R> {
        use block2::RcBlock;

        #[cfg(test)]
        if DIRECT.with(|d| d.get()) {
            return Some(f());
        }

        #[link(name = "System")]
        extern "C" {
            // dispatch_get_main_queue() is a macro for the main queue's
            // struct itself (_dispatch_main_q in libSystem).
            static _dispatch_main_q: u8;
            fn dispatch_sync(queue: *mut c_void, block: *mut c_void);
        }

        // SAFETY: pthread_main_np answers whether this is the main thread.
        if unsafe { libc::pthread_main_np() } != 0 {
            return Some(f());
        }
        let slot: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
        let slot2 = slot.clone();
        let call = Arc::new(Mutex::new(Some(f)));
        let call2 = call.clone();
        let block = RcBlock::new(move || {
            if let Some(f) = call2.lock().unwrap().take() {
                *slot2.lock().unwrap() = Some(f());
            }
        });
        // SAFETY: our own block, run on the main queue before dispatch_sync returns.
        unsafe {
            let main = &_dispatch_main_q as *const u8 as *mut c_void;
            dispatch_sync(main, &*block as *const _ as *mut c_void);
        }
        let got = slot.lock().unwrap().take();
        got
    }

    fn current_picture() -> Option<String> {
        use core_foundation::base::TCFType;
        use core_foundation::url::{CFURL, CFURLRef};
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}

        on_main(|| {
            // SAFETY: AppKit's own workspace and main screen, on the main thread.
            unsafe {
                let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                if ws.is_null() {
                    return None;
                }
                let screen: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
                if screen.is_null() {
                    return None;
                }
                let url: *mut AnyObject = msg_send![ws, desktopImageURLForScreen: screen];
                if url.is_null() {
                    return None;
                }
                let cf = CFURL::wrap_under_get_rule(url as CFURLRef);
                cf.to_path().map(|p| p.to_string_lossy().into_owned())
            }
        })
        .flatten()
    }

    // Windows' laying, as NSImageScaling and clipping, as AppKit reads them
    // back: fit is NSImageScaleProportionallyUpOrDown without clipping (0,
    // scale proportionally down, AppKit turns into 3 with clipping); stretch
    // the axes; centre at its own size; fill (and span and tile)
    // proportionally up or down with clipping.
    fn laying(position: &str) -> (i64, bool) {
        match position {
            "fit" => (3, false),
            "stretch" => (1, false),
            "center" => (2, false),
            _ => (3, true),
        }
    }

    // A screen's NSScreenNumber (the display's CGDirectDisplayID), 0 when it
    // has none. On the main thread, on a screen of NSScreen.screens.
    unsafe fn id_of(screen: *mut objc2::runtime::AnyObject) -> u32 {
        use objc2::runtime::AnyObject;
        use objc2::{msg_send};
        use objc2_foundation::NSString;

        let dd: *mut AnyObject = msg_send![screen, deviceDescription];
        if dd.is_null() {
            return 0;
        }
        let key = NSString::from_str("NSScreenNumber");
        let num: *mut AnyObject = msg_send![dd, objectForKey: &*key];
        if num.is_null() {
            return 0;
        }
        let id: isize = msg_send![num, integerValue];
        id as u32
    }

    // What a display's own options say of its laying (NSWorkspaceDesktopImage
    // ScalingKey and NSWorkspaceDesktopImageAllowClippingKey), back to
    // POSITIONS. On the main thread, on the NSDictionary AppKit gave.
    unsafe fn position_of(options: *mut objc2::runtime::AnyObject) -> String {
        use core_foundation::base::TCFType;
        use core_foundation::boolean::CFBoolean;
        use core_foundation::dictionary::CFDictionary;
        use core_foundation::number::CFNumber;
        use core_foundation::string::CFString;
        use objc2::runtime::AnyObject;

        if options.is_null() {
            return "fill".to_string();
        }
        let d: CFDictionary<CFString, core_foundation::base::CFType> = CFDictionary::wrap_under_get_rule(options as core_foundation::dictionary::CFDictionaryRef);
        let at = |key: &str| d.find(&CFString::new(key)).map(|v| v.clone());
        let number = |key: &str| at(key).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64());
        let clip = at("NSWorkspaceDesktopImageAllowClippingKey").and_then(|v| {
            v.downcast::<CFNumber>().and_then(|n| n.to_i64()).map(|n| n != 0).or_else(|| v.downcast::<CFBoolean>().map(bool::from))
        }).unwrap_or(false);
        let scale = number("NSWorkspaceDesktopImageScalingKey").unwrap_or(3);
        match (scale, clip) {
            (3, false) => "fit",
            (1, _) => "stretch",
            (2, _) => "center",
            _ => "fill",
        }
        .to_string()
    }

    // Every display as the desktop has it now, on the main thread: its id,
    // its file and its laying.
    pub(super) fn screens_now() -> Vec<Screen> {
        use core_foundation::base::TCFType;
        use core_foundation::url::{CFURL, CFURLRef};
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}

        on_main(|| {
            let mut out = Vec::new();
            // SAFETY: AppKit's own workspace and screens, on the main thread.
            unsafe {
                let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let list: *mut AnyObject = msg_send![class!(NSScreen), screens];
                if ws.is_null() || list.is_null() {
                    return out;
                }
                let count: usize = msg_send![list, count];
                for i in 0..count {
                    let screen: *mut AnyObject = msg_send![list, objectAtIndex: i];
                    if screen.is_null() {
                        continue;
                    }
                    let id = id_of(screen);
                    if id == 0 {
                        continue;
                    }
                    let url: *mut AnyObject = msg_send![ws, desktopImageURLForScreen: screen];
                    let file = if url.is_null() {
                        String::new()
                    } else {
                        CFURL::wrap_under_get_rule(url as CFURLRef).to_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
                    };
                    let opts: *mut AnyObject = msg_send![ws, desktopImageOptionsForScreen: screen];
                    out.push(Screen { id, file, position: position_of(opts) });
                }
            }
            out
        })
        .unwrap_or_default()
    }

    // The picture on one display (Some(id)) or on every display (None), laid
    // as `position` says.
    pub(super) fn apply_to(only: Option<u32>, file: &str, position: &str) -> bool {
        use core_foundation::base::TCFType;
        use core_foundation::dictionary::CFDictionary;
        use core_foundation::number::CFNumber;
        use core_foundation::string::CFString;
        use core_foundation::url::CFURL;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}

        let Some(url) = CFURL::from_path(file, false) else { return false };
        let (scale, clip) = laying(position);
        let options = CFDictionary::from_CFType_pairs(&[
            (CFString::new("NSWorkspaceDesktopImageScalingKey"), CFNumber::from(scale)),
            (CFString::new("NSWorkspaceDesktopImageAllowClippingKey"), CFNumber::from(if clip { 1i64 } else { 0 })),
        ]);
        let file = file.to_string();
        on_main(move || {
            // SAFETY: AppKit's own workspace and screens, on the main thread;
            // the options dictionary is CF's, bridged to NSDictionary.
            unsafe {
                let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                if ws.is_null() {
                    return false;
                }
                let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
                if screens.is_null() {
                    return false;
                }
                let count: usize = msg_send![screens, count];
                let opts = options.as_concrete_TypeRef() as *const AnyObject;
                let mut touched = 0usize;
                let mut all = true;
                for i in 0..count {
                    let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                    if screen.is_null() {
                        continue;
                    }
                    if let Some(only) = only {
                        if id_of(screen) != only {
                            continue;
                        }
                    }
                    touched += 1;
                    let err: *mut AnyObject = std::ptr::null_mut();
                    let ok: bool = msg_send![ws, setDesktopImageURL: url.as_concrete_TypeRef() as *mut AnyObject forScreen: screen options: opts error: err];
                    all &= ok;
                }
                let ok = touched > 0 && all;
                if !ok {
                    note(format!("could not set the desktop picture to {file}"));
                }
                ok
            }
        })
        .unwrap_or(false)
    }

    fn set_desktop(file: &str, position: &str) -> bool {
        apply_to(None, file, position)
    }

    fn load() -> State {
        let mut st = std::fs::read_to_string(state_path())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|v| State {
                slideshow: v["slideshow"].as_bool().unwrap_or(false),
                file: v["file"].as_str().unwrap_or("").to_string(),
                folder: v["folder"].as_str().unwrap_or("").to_string(),
                position: v["position"].as_str().unwrap_or("fill").to_string(),
                every: v["every"].as_u64().unwrap_or(1_800_000) as u32,
                shuffle: v["shuffle"].as_bool().unwrap_or(false),
                screens: Vec::new(),
            })
            .unwrap_or_default();
        if !POSITIONS.contains(&st.position.as_str()) {
            st.position = "fill".to_string();
        }
        if st.every == 0 {
            st.every = 1_800_000;
        }
        if st.file.is_empty() {
            if let Some(file) = current_picture() {
                st.file = file;
            }
        }
        st
    }

    fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
        let mut slot = STATE.lock().unwrap();
        if slot.is_none() {
            *slot = Some(load());
        }
        f(slot.as_mut().unwrap())
    }

    fn save() {
        let st = STATE.lock().unwrap().clone().unwrap_or_default();
        let v = json!({ "slideshow": st.slideshow, "file": st.file, "folder": st.folder, "position": st.position, "every": st.every, "shuffle": st.shuffle });
        let _ = std::fs::write(state_path(), v.to_string());
    }

    fn pictures(folder: &str) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| PICTURES.contains(&x.to_ascii_lowercase().as_str())))
            .filter_map(|p| p.to_str().map(str::to_string))
            .collect();
        all.sort_by_key(|p| p.to_lowercase());
        all
    }

    fn pick_random(files: &[String]) -> String {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize).unwrap_or(0);
        files[nanos % files.len()].clone()
    }

    // The pictures turned while she runs: every `every` ms, shuffled or in
    // name order, whichever of the folder is not showing now.
    fn start_turning() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            TURNING.store(true, Ordering::SeqCst);
            crate::spawn_named("wallpaper", move || loop {
                std::thread::sleep(Duration::from_secs(5));
                let (slideshow, every) = with_state(|s| (s.slideshow, u64::from(s.every)));
                if !slideshow {
                    *LAST_TURN.lock().unwrap() = None;
                    continue;
                }
                let due = {
                    let mut last = LAST_TURN.lock().unwrap();
                    match *last {
                        Some(at) => at.elapsed().as_millis() as u64 >= every,
                        None => {
                            *last = Some(Instant::now());
                            false
                        }
                    }
                };
                if due {
                    if step(true) {
                        *LAST_TURN.lock().unwrap() = Some(Instant::now());
                    }
                }
            });
        });
    }

    // At her start: a slideshow kept in paper.json goes on turning without
    // the settings opened (set_folder was what began it before).
    pub fn start() {
        let (slideshow, folder) = with_state(|s| (s.slideshow, s.folder.clone()));
        if slideshow && !folder.is_empty() {
            *LAST_TURN.lock().unwrap() = Some(Instant::now());
            start_turning();
        }
    }

    pub fn now() -> Value {
        with_state(|s| {
            json!({
                "slideshow": s.slideshow,
                "file": s.file,
                "folder": s.folder,
                "position": s.position,
                "every": s.every,
                "shuffle": s.shuffle,
                "canUndo": !BEFORE.lock().unwrap().is_empty(),
            })
        })
    }

    // One picture, on every display; a slideshow ends.
    pub fn set_picture(path: &str) -> bool {
        let position = with_state(|s| s.position.clone());
        let ok = set_desktop(path, &position);
        if ok {
            with_state(|s| {
                s.slideshow = false;
                s.file = path.to_string();
            });
            save();
        }
        ok
    }

    // A folder's pictures in turn, from now: the first (or a shuffled one)
    // at once, then every `every` ms while she runs.
    pub fn set_folder(path: &str) -> bool {
        let files = pictures(path);
        if files.is_empty() {
            note(format!("no pictures in {path}"));
            return false;
        }
        let (position, shuffle) = with_state(|s| (s.position.clone(), s.shuffle));
        let file = if shuffle { pick_random(&files) } else { files[0].clone() };
        let ok = set_desktop(&file, &position);
        if ok {
            with_state(|s| {
                s.slideshow = true;
                s.folder = path.to_string();
                s.file = file.clone();
            });
            save();
            *LAST_TURN.lock().unwrap() = Some(Instant::now());
            start_turning();
        }
        ok
    }

    pub fn set_position(name: &str) -> bool {
        if !POSITIONS.contains(&name) {
            return false;
        }
        with_state(|s| s.position = name.to_string());
        let (file, position) = with_state(|s| (s.file.clone(), s.position.clone()));
        let ok = file.is_empty() || set_desktop(&file, &position);
        if ok {
            save();
        }
        ok
    }

    pub fn set_turns(every: Option<u32>, shuffle: Option<bool>) -> bool {
        with_state(|s| {
            if let Some(e) = every.filter(|e| EVERY.contains(e)) {
                s.every = e;
            }
            if let Some(sh) = shuffle {
                s.shuffle = sh;
            }
        });
        save();
        true
    }

    pub fn remember() {
        // Each display's own paper as it is now is what an undo puts back.
        let actual = screens_now();
        let mut s = with_state(|s| s.clone());
        if !actual.is_empty() {
            s.screens = actual;
        }
        let mut before = BEFORE.lock().unwrap();
        before.push(s);
        if before.len() > 20 {
            before.remove(0);
        }
    }

    pub fn undo() -> bool {
        let Some(prev) = BEFORE.lock().unwrap().pop() else { return false };
        note(format!("undo: back to {}", prev.file));
        let ok = if prev.screens.is_empty() {
            prev.file.is_empty() || set_desktop(&prev.file, &prev.position)
        } else {
            // Each display back to its own picture and laying (a picture gone
            // since is said, and left as it is).
            let mut all = true;
            for s in &prev.screens {
                if s.file.is_empty() {
                    continue;
                }
                if !apply_to(Some(s.id), &s.file, &s.position) {
                    note(format!("undo: display {} did not take {}", s.id, s.file));
                    all = false;
                }
            }
            all
        };
        if ok {
            with_state(|s| {
                let mut back = prev;
                back.screens.clear();
                *s = back;
            });
            save();
        }
        ok
    }

    fn step(forward: bool) -> bool {
        let (slideshow, folder, shuffle, current, position) = with_state(|s| (s.slideshow, s.folder.clone(), s.shuffle, s.file.clone(), s.position.clone()));
        if !slideshow || folder.is_empty() {
            return false;
        }
        let files = pictures(&folder);
        if files.len() < 2 {
            return false;
        }
        let file = if shuffle {
            let mut pick = pick_random(&files);
            if pick.eq_ignore_ascii_case(&current) {
                pick = if forward { files[0].clone() } else { files[files.len() - 1].clone() };
            }
            pick
        } else {
            let at = files.iter().position(|f| f.eq_ignore_ascii_case(&current)).unwrap_or(0);
            let next = if forward { (at + 1) % files.len() } else { (at + files.len() - 1) % files.len() };
            files[next].clone()
        };
        let ok = set_desktop(&file, &position);
        if ok {
            with_state(|s| s.file = file.clone());
            save();
            note(format!("showing {file}"));
        }
        ok
    }

    pub fn next() -> bool {
        step(true)
    }

    pub fn previous() -> bool {
        step(false)
    }

    // A picture or a folder picked in the Mac's own open panel (NSOpenPanel),
    // on the main thread.
    pub fn pick(folder: bool, title: &str, _pictures: &str, _owner: isize) -> Option<String> {
        pick_panel(folder, title, None)
    }

    pub fn pick_file(title: &str, _name: &str, spec: &str, _owner: isize) -> Option<String> {
        let types: Vec<String> = spec.split([';', ',']).filter_map(|s| s.trim().strip_prefix("*.").map(str::to_string)).collect();
        pick_panel(false, title, (!types.is_empty()).then_some(types))
    }

    fn pick_panel(folder: bool, title: &str, types: Option<Vec<String>>) -> Option<String> {
        use core_foundation::array::CFArray;
        use core_foundation::base::TCFType;
        use core_foundation::string::{CFString, CFStringRef};
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}

        let title = title.to_string();
        on_main(move || {
            // SAFETY: AppKit on the main thread; the panel and its strings
            // live for the calls; runModal answers NSModalResponseOK (1).
            unsafe {
                let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                if !app.is_null() {
                    let _: () = msg_send![app, activateIgnoringOtherApps: true];
                }
                let panel: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
                if panel.is_null() {
                    return None;
                }
                let text = CFString::new(&title);
                let _: () = msg_send![panel, setTitle: text.as_concrete_TypeRef() as *mut AnyObject];
                let _: () = msg_send![panel, setCanChooseFiles: !folder];
                let _: () = msg_send![panel, setCanChooseDirectories: folder];
                let _: () = msg_send![panel, setAllowsMultipleSelection: false];
                if let Some(types) = types {
                    let list: Vec<CFString> = types.iter().map(|t| CFString::new(t)).collect();
                    let arr = CFArray::from_CFTypes(&list);
                    let _: () = msg_send![panel, setAllowedFileTypes: arr.as_concrete_TypeRef() as *mut AnyObject];
                }
                let response: isize = msg_send![panel, runModal];
                if response != 1 {
                    return None;
                }
                let url: *mut AnyObject = msg_send![panel, URL];
                if url.is_null() {
                    return None;
                }
                let path: *mut AnyObject = msg_send![url, path];
                if path.is_null() {
                    return None;
                }
                Some(CFString::wrap_under_get_rule(path as CFStringRef).to_string())
            }
        })
        .flatten()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use serde_json::Value;

    pub fn now() -> Value {
        Value::Null
    }
    pub fn set_picture(_path: &str) -> bool {
        false
    }
    pub fn set_folder(_path: &str) -> bool {
        false
    }
    pub fn set_position(_name: &str) -> bool {
        false
    }
    pub fn set_turns(_every: Option<u32>, _shuffle: Option<bool>) -> bool {
        false
    }
    pub fn remember() {}
    pub fn notes() -> Vec<String> {
        Vec::new()
    }
    pub fn undo() -> bool {
        false
    }
    pub fn previous() -> bool {
        false
    }
    pub fn next() -> bool {
        false
    }
    pub fn pick(_folder: bool, _title: &str, _pictures: &str, _owner: isize) -> Option<String> {
        None
    }
    pub fn pick_file(_title: &str, _name: &str, _spec: &str, _owner: isize) -> Option<String> {
        None
    }
}

pub use imp::{next, notes, now, pick, pick_file, previous, remember, set_folder, set_picture, set_position, set_turns, undo};

// At her start: a slideshow kept goes on turning (a Mac's own thread; Windows'
// slideshow is the system's own and goes on by itself).
pub fn start() {
    #[cfg(target_os = "macos")]
    imp::start();
}

#[cfg(test)]
mod tests {
    // Reads this machine's desktop, changing nothing: run by hand
    // (cargo test paper -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn reads_the_desktop() {
        let now = super::now();
        println!("desktop: {now}");
        assert!(now.get("position").is_some());
    }

    // On a Mac with two displays: A on one, B on the other, C on both; undo
    // puts A and B back, each with its own laying. Changes the real desktop
    // for a moment and puts it back as it was: run by hand,
    // cargo test --locked undo_puts_each_display_back -- --ignored --nocapture
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn undo_puts_each_display_back() {
        super::imp::direct(|| undo_puts_each_display_back_on_this_mac());
    }

    #[cfg(target_os = "macos")]
    fn undo_puts_each_display_back_on_this_mac() {
        let was = super::imp::screens_now();
        if was.len() < 2 {
            println!("one display only ({was:?}): nothing to try");
            return;
        }
        let wallpapers = std::path::Path::new("../wallpapers");
        let mut pics: Vec<String> = std::fs::read_dir(wallpapers)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| ["jpg", "jpeg", "png"].contains(&x.to_ascii_lowercase().as_str())))
            .filter_map(|p| std::fs::canonicalize(&p).ok())
            .filter_map(|p| p.to_str().map(str::to_string))
            .collect();
        pics.sort();
        assert!(pics.len() >= 3, "three pictures in {wallpapers:?}");
        let (a, b, c) = (&pics[0], &pics[1], &pics[2]);
        let (one, two) = (&was[0], &was[1]);
        // Put the desktop and paper.json back as they were, panicking or not.
        let path = crate::data::folder().join("paper.json");
        let kept = std::fs::read(&path).ok();
        struct Restore {
            was: Vec<super::imp::Screen>,
            path: std::path::PathBuf,
            kept: Option<Vec<u8>>,
        }
        impl Drop for Restore {
            fn drop(&mut self) {
                for s in &self.was {
                    if !s.file.is_empty() {
                        let _ = super::imp::apply_to(Some(s.id), &s.file, &s.position);
                    }
                }
                match &self.kept {
                    Some(bytes) => {
                        let _ = std::fs::write(&self.path, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(&self.path);
                    }
                }
            }
        }
        let _restore = Restore { was: was.clone(), path, kept };
        // The desktop takes a change a moment later (NSWorkspace's own read
        // is stale right after the write): look until it has, 3 s at most.
        let until = |want: &dyn Fn(&super::imp::Screen) -> bool| {
            let t0 = std::time::Instant::now();
            loop {
                let now = super::imp::screens_now();
                if (want(&now[0]) && want(&now[now.len() - 1])) || t0.elapsed() > std::time::Duration::from_secs(3) {
                    return now;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        };
        // A on one display, B on the other, each its own laying.
        assert!(super::imp::apply_to(Some(one.id), a, "fit"));
        assert!(super::imp::apply_to(Some(two.id), b, "stretch"));
        let ab = until(&|s| s.file == *a || s.file == *b);
        println!("A/B: {ab:?}");
        // C on every display, then undo.
        super::remember();
        assert!(super::imp::apply_to(None, c, "fill"));
        let both = until(&|s| s.file == *c);
        println!("C: {both:?}");
        assert!(both.iter().all(|s| s.file.as_str() == c.as_str()), "both displays show C: {both:?}");
        assert!(super::undo());
        let back = until(&|s| s.file == *a || s.file == *b);
        println!("undo: {back:?}");
        let of = |id: u32| back.iter().find(|s| s.id == id).cloned().unwrap_or_default();
        assert_eq!((of(one.id).file.as_str(), of(one.id).position.as_str()), (a.as_str(), "fit"));
        assert_eq!((of(two.id).file.as_str(), of(two.id).position.as_str()), (b.as_str(), "stretch"));
    }
}
