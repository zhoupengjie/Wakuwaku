// The displays' work areas (and the whole of each), in physical pixels, read now and then (a window
// getter waits on the main thread, so not on every move).
use tauri::{AppHandle, Monitor};
pub use waku_desktop::screen::{Area, Screens, number};

fn area(m: &Monitor) -> Area {
    let wa = m.work_area();
    let (p, s) = (m.position(), m.size());
    Area { x: wa.position.x, y: wa.position.y, w: wa.size.width as i32, h: wa.size.height as i32, sf: m.scale_factor(), mon: (p.x, p.y, s.width as i32, s.height as i32) }
}

pub fn read(app: &AppHandle) -> Screens {
    let monitors = crate::main_wait::monitors(app);
    Screens {
        areas: monitors.iter().map(area).collect(),
        primary: crate::main_wait::primary_monitor(app).map(|m| area(&m)),
        names: monitors
            .iter()
            .map(|m| {
                let mon = area(m).mon;
                (mon, m.name().cloned(), crate::desk::key_for(m.name().map(String::as_str), mon))
            })
            .collect(),
    }
}

// The pointer, in the physical pixels of a window whose display has the scale
// sf. On a Mac Tauri gives it in the primary display's scale, wherever it is,
// while each window's place is in its own display's: on a second display of
// another scale she never saw the pointer over her and could not be clicked
// (2026-10-14). Elsewhere the two agree.
pub fn cursor(sh: &crate::Shared, sf: f64) -> Option<(i32, i32)> {
    let c = crate::main_wait::cursor(&sh.app)?;
    #[cfg(target_os = "macos")]
    let (x, y) = {
        let primary = sh.screens().primary.map_or(1.0, |a| a.sf);
        waku_desktop::screen::rescale_cursor((c.x, c.y), primary, sf)
    };
    #[cfg(not(target_os = "macos"))]
    let (x, y) = {
        let _ = sf;
        (c.x, c.y)
    };
    Some((x.round() as i32, y.round() as i32))
}
