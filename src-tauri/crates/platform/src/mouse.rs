// Whether any of the mouse's buttons is held right now: the left, the
// right, the middle (a tab closed), the two at the side.
#[cfg(windows)]
pub fn any_down() -> Option<bool> {
    use crate::win32::GetAsyncKeyState;

    // SAFETY: a plain user32 call with no pointers.
    Some([0x01, 0x02, 0x04, 0x05, 0x06].iter().any(|&key| unsafe { GetAsyncKeyState(key) } as u16 & 0x8000 != 0))
}

#[cfg(not(windows))]
pub fn any_down() -> Option<bool> {
    None
}
