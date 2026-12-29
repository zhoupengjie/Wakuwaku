//! What Win+digit, Win+T and Win+B do on her taskbar.
use serde_json::Value;

// What a press of a digit with Win asks of the program in that place, by
// the keys held with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    // Started, to the front, minimized, its windows in turn (Win alone).
    Press,
    // Another of it (Shift).
    New,
    // Another of it, as administrator (Ctrl+Shift).
    Admin,
    // Its window last in front (Ctrl).
    Last,
    // Its jump list (Alt): none on her taskbar yet.
    Jump,
}

const HOWS: [How; 5] = [How::Press, How::New, How::Admin, How::Last, How::Jump];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    // The program in this place on her strip (0 the first; Win+0 is 9).
    App(usize, How),
    // The keyboard on her programs' buttons (from the last: back) or her tray.
    Focus { tray: bool, back: bool },
}

// The keys held with a key, as the hook reads them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    pub win: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

// What the hook does with a key: lets it go on; takes it; takes it and
// acts (the mask key sent with it, mask_now).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Take,
    Act(Act),
}

const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const VK_B: u32 = 0x42;
const VK_T: u32 = 0x54;

// Each key of ours, a bit of what is held: the ten digits, T, B.
fn bit(vk: u32) -> Option<u16> {
    match vk {
        0x30..=0x39 => Some(1 << (vk - 0x30)),
        VK_T => Some(1 << 10),
        VK_B => Some(1 << 11),
        _ => None,
    }
}

// A key the hook needs to look at more closely: one of ours, or Win.
pub fn watched(vk: u32) -> bool {
    bit(vk).is_some() || vk == VK_LWIN || vk == VK_RWIN
}

// What a press of one of ours asks for, with these held; None: Windows'
// own (no Win, or with keys Windows' taskbar does not use with it: Win+Alt+B
// is Windows' HDR, Win+Ctrl+Shift+B starts the display driver again). The
// top row's digits alone, as Windows' (the number pad's are not its).
pub fn act_of(vk: u32, m: Mods) -> Option<Act> {
    if !m.win {
        return None;
    }
    match vk {
        0x30..=0x39 => {
            let slot = if vk == 0x30 { 9 } else { (vk - 0x31) as usize };
            let how = match (m.shift, m.ctrl, m.alt) {
                (false, false, false) => How::Press,
                (true, false, false) => How::New,
                (true, true, false) => How::Admin,
                (false, true, false) => How::Last,
                (false, false, true) => How::Jump,
                _ => return None,
            };
            Some(Act::App(slot, how))
        }
        VK_T if !m.ctrl && !m.alt => Some(Act::Focus { tray: false, back: m.shift }),
        VK_B if !m.ctrl && !m.alt && !m.shift => Some(Act::Focus { tray: true, back: false }),
        _ => None,
    }
}

// A key through the hook, and those of ours held after it: a press of ours
// with Win acts, and is held; its repeats (held down) are taken with
// nothing done, and its release is taken too, wherever Win is by then.
// Win let go, none is held any more: a release missed (the secure desktop
// of Ctrl+Alt+Del came between) never takes a later press. One held
// without Win now is not ours any more either.
pub fn decide(vk: u32, up: bool, m: Mods, held: u16) -> (Verdict, u16) {
    if vk == VK_LWIN || vk == VK_RWIN {
        return (Verdict::Pass, if up { 0 } else { held });
    }
    let Some(b) = bit(vk) else { return (Verdict::Pass, held) };
    if up {
        return if held & b != 0 { (Verdict::Take, held & !b) } else { (Verdict::Pass, held) };
    }
    if held & b != 0 && m.win {
        return (Verdict::Take, held);
    }
    match act_of(vk, m) {
        Some(act) => (Verdict::Act(act), held | b),
        None => (Verdict::Pass, held & !b),
    }
}

// Start kept closed: the mask key goes with each press of ours that acts,
// Win being held then; not with a repeat nor a release (one is enough
// before Win comes up).
pub fn masks(v: Verdict) -> bool {
    matches!(v, Verdict::Act(_))
}

// An act as a thread message's wParam, and back.
pub fn encode(act: Act) -> usize {
    match act {
        Act::App(slot, how) => (slot & 0xF) | (HOWS.iter().position(|h| *h == how).unwrap_or(0) << 4),
        Act::Focus { tray, back } => 0x100 | tray as usize | (back as usize) << 1,
    }
}

pub fn decode(w: usize) -> Option<Act> {
    if w & 0x100 != 0 {
        return Some(Act::Focus { tray: w & 1 != 0, back: w & 2 != 0 });
    }
    let how = *HOWS.get(w >> 4)?;
    (w & 0xF < 10).then_some(Act::App(w & 0xF, how))
}

// The programs' buttons in the order her strip shows them (island.ts
// orderedApps): those dragged into an order first, in it (taskbarOrder,
// their keys), the rest after, as they came.
pub fn ordered(list: &Value, order: &[String]) -> Vec<Value> {
    let rank = |a: &Value| a["app"].as_str().and_then(|k| order.iter().position(|o| o == k)).unwrap_or(usize::MAX);
    let mut apps: Vec<(usize, &Value)> = list.as_array().into_iter().flatten().enumerate().collect();
    apps.sort_by_key(|&(n, a)| (rank(a), n));
    apps.into_iter().map(|(_, a)| a.clone()).collect()
}

// What a press asks of a program: started; its one window to the front or
// minimized when in front (as a press on its button: Toggle); one window
// to the front (Bring); nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Start,
    Toggle(isize),
    Bring(isize),
    Nothing,
}

// By its windows as its button lists them, the window in front, and its
// windows as they lie (the top one first: the one last in front). Several:
// the one last in front first, then each press the next after the one in
// front, round again after the last, as Windows 11's Win+digit goes
// through them. A window already in front is not brought again.
pub fn target(how: How, windows: &[isize], front: isize, stack: &[isize]) -> Target {
    let last = || stack.iter().copied().find(|h| windows.contains(h)).or(windows.first().copied());
    let bring = |h: Option<isize>| h.filter(|&h| h != front).map_or(Target::Nothing, Target::Bring);
    match how {
        How::Jump => Target::Nothing,
        How::New | How::Admin => Target::Start,
        _ if windows.is_empty() => Target::Start,
        How::Last => bring(last()),
        How::Press if windows.len() == 1 => Target::Toggle(windows[0]),
        How::Press => match windows.iter().position(|&w| w == front) {
            Some(i) => bring(Some(windows[(i + 1) % windows.len()])),
            None => bring(last()),
        },
    }
}

// The key as said in the log: Win+Shift+2.
pub fn said(act: Act) -> String {
    match act {
        Act::App(slot, how) => {
            let mods = match how {
                How::Press => "",
                How::New => "Shift+",
                How::Admin => "Ctrl+Shift+",
                How::Last => "Ctrl+",
                How::Jump => "Alt+",
            };
            format!("Win+{mods}{}", (slot + 1) % 10)
        }
        Act::Focus { tray: true, .. } => "Win+B".into(),
        Act::Focus { back, .. } => format!("Win+{}T", if back { "Shift+" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WIN: Mods = Mods { win: true, shift: false, ctrl: false, alt: false };
    const NONE: Mods = Mods { win: false, shift: false, ctrl: false, alt: false };

    fn with(shift: bool, ctrl: bool, alt: bool) -> Mods {
        Mods { win: true, shift, ctrl, alt }
    }

    #[test]
    fn a_digit_with_win_is_the_program_in_that_place() {
        assert_eq!(act_of(0x31, WIN), Some(Act::App(0, How::Press)));
        assert_eq!(act_of(0x39, WIN), Some(Act::App(8, How::Press)));
        // Win+0, the tenth.
        assert_eq!(act_of(0x30, WIN), Some(Act::App(9, How::Press)));
        assert_eq!(act_of(0x33, with(true, false, false)), Some(Act::App(2, How::New)));
        assert_eq!(act_of(0x33, with(false, true, false)), Some(Act::App(2, How::Last)));
        assert_eq!(act_of(0x33, with(true, true, false)), Some(Act::App(2, How::Admin)));
        assert_eq!(act_of(0x33, with(false, false, true)), Some(Act::App(2, How::Jump)));
        // Combinations Windows' taskbar has none for are Windows' own.
        assert_eq!(act_of(0x33, with(false, true, true)), None);
        assert_eq!(act_of(0x33, with(true, false, true)), None);
        // No Win: typing.
        assert_eq!(act_of(0x31, NONE), None);
        // The number pad's digits are not Windows' taskbar's.
        assert_eq!(act_of(0x61, WIN), None);
    }

    #[test]
    fn win_t_and_win_b_and_nothing_else() {
        assert_eq!(act_of(0x54, WIN), Some(Act::Focus { tray: false, back: false }));
        assert_eq!(act_of(0x54, with(true, false, false)), Some(Act::Focus { tray: false, back: true }));
        assert_eq!(act_of(0x42, WIN), Some(Act::Focus { tray: true, back: false }));
        // Win+Alt+B (HDR), Win+Ctrl+Shift+B (the display driver started again): Windows'.
        assert_eq!(act_of(0x42, with(false, false, true)), None);
        assert_eq!(act_of(0x42, with(true, true, false)), None);
        // Win+D, Win+E, Win+Shift+S, Win+Space, Win+Tab, Win+L, Win+A: Windows'.
        for vk in [0x44, 0x45, 0x53, 0x20, 0x09, 0x4C, 0x41] {
            assert_eq!(act_of(vk, WIN), None, "{vk:#x}");
            assert_eq!(decide(vk, false, with(true, false, false), 0).0, Verdict::Pass, "{vk:#x}");
        }
    }

    #[test]
    fn a_press_taken_is_taken_to_its_release_and_win_never() {
        // Win down: passed, whatever.
        let (v, held) = decide(0x5B, false, NONE, 0);
        assert_eq!((v, held), (Verdict::Pass, 0));
        // Win+2: acts, the mask key with it.
        let (v, held) = decide(0x32, false, WIN, held);
        assert_eq!(v, Verdict::Act(Act::App(1, How::Press)));
        assert!(masks(v));
        assert_ne!(held, 0);
        // Held down, it repeats: taken, nothing done, no mask.
        let (v, held) = decide(0x32, false, WIN, held);
        assert_eq!(v, Verdict::Take);
        assert!(!masks(v));
        // Its release: taken.
        let (v, held) = decide(0x32, true, WIN, held);
        assert_eq!(v, Verdict::Take);
        assert!(!masks(v));
        assert_eq!(held, 0);
        // Win up: passed (Windows sees it; the mask key went before it).
        assert_eq!(decide(0x5B, true, NONE, held), (Verdict::Pass, 0));
        // RWin as LWin.
        assert_eq!(decide(0x5C, false, NONE, 0).0, Verdict::Pass);
    }

    #[test]
    fn a_release_after_win_went_up_and_typing_after() {
        let (_, held) = decide(0x31, false, WIN, 0);
        // Win let go first: none held any more; the digit's release is the window's.
        let (_, held) = decide(0x5B, true, NONE, held);
        assert_eq!(held, 0);
        assert_eq!(decide(0x31, true, NONE, held).0, Verdict::Pass);
        // A release missed (the secure desktop between): typing the digit
        // without Win is typing, and it is no longer held.
        let (_, held) = decide(0x31, false, WIN, 0);
        let (v, held) = decide(0x31, false, NONE, held);
        assert_eq!((v, held), (Verdict::Pass, 0));
        // Plain typing never touches what is held.
        assert_eq!(decide(0x35, false, NONE, 0), (Verdict::Pass, 0));
        assert_eq!(decide(0x41, false, WIN, 0b1), (Verdict::Pass, 0b1));
    }

    #[test]
    fn acts_go_through_a_message_and_back() {
        for slot in 0..10 {
            for how in HOWS {
                assert_eq!(decode(encode(Act::App(slot, how))), Some(Act::App(slot, how)));
            }
        }
        for tray in [false, true] {
            for back in [false, true] {
                assert_eq!(decode(encode(Act::Focus { tray, back })), Some(Act::Focus { tray, back }));
            }
        }
        assert_eq!(decode(0x0A), None);
        assert_eq!(decode(0x50), None);
    }

    #[test]
    fn in_the_order_her_strip_shows() {
        let list = json!([{ "app": "a" }, { "app": "b" }, { "app": "c" }, { "app": "d" }]);
        let keys = |v: Vec<Value>| v.iter().map(|a| a["app"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(keys(ordered(&list, &[])), ["a", "b", "c", "d"]);
        // Dragged: c first, then a; the rest as they came; a key no longer there skipped.
        let order = ["c".to_string(), "gone".to_string(), "a".to_string()];
        assert_eq!(keys(ordered(&list, &order)), ["c", "a", "b", "d"]);
        assert!(ordered(&Value::Null, &order).is_empty());
    }

    #[test]
    fn what_a_press_does_to_a_programs_windows() {
        // Not running: started; so too for another of it, whatever runs.
        assert_eq!(target(How::Press, &[], 0, &[]), Target::Start);
        assert_eq!(target(How::Last, &[], 0, &[]), Target::Start);
        assert_eq!(target(How::New, &[5], 5, &[5]), Target::Start);
        assert_eq!(target(How::Admin, &[5], 5, &[5]), Target::Start);
        assert_eq!(target(How::Jump, &[5], 0, &[5]), Target::Nothing);
        // One window: as a press on its button (to the front, or minimized in front).
        assert_eq!(target(How::Press, &[5], 9, &[5]), Target::Toggle(5));
        assert_eq!(target(How::Press, &[5], 5, &[5]), Target::Toggle(5));
        // Several, none in front: the one last in front (on top of them).
        assert_eq!(target(How::Press, &[1, 2, 3], 9, &[9, 3, 1, 2]), Target::Bring(3));
        // One in front: the next, round again after the last.
        assert_eq!(target(How::Press, &[1, 2, 3], 1, &[1, 3, 2]), Target::Bring(2));
        assert_eq!(target(How::Press, &[1, 2, 3], 3, &[3, 1, 2]), Target::Bring(1));
        // Ctrl: the one last in front, not again when it is in front.
        assert_eq!(target(How::Last, &[1, 2, 3], 9, &[2, 9, 3]), Target::Bring(2));
        assert_eq!(target(How::Last, &[1, 2, 3], 2, &[2, 3]), Target::Nothing);
        // None of them found lying anywhere (gone since): the first listed.
        assert_eq!(target(How::Last, &[1, 2], 9, &[]), Target::Bring(1));
    }

    #[test]
    fn the_keys_as_the_log_says_them() {
        assert_eq!(said(Act::App(0, How::Press)), "Win+1");
        assert_eq!(said(Act::App(9, How::New)), "Win+Shift+0");
        assert_eq!(said(Act::App(3, How::Admin)), "Win+Ctrl+Shift+4");
        assert_eq!(said(Act::Focus { tray: false, back: true }), "Win+Shift+T");
        assert_eq!(said(Act::Focus { tray: true, back: false }), "Win+B");
    }
}
