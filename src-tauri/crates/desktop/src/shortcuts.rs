//! A single shortcut vocabulary for Windows and macOS.
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_NOREPEAT: u32 = 0x4000;

// Parses shortcut string like "Alt+Y", "Ctrl+Shift+F5".
// Requirements:
// - Must include Ctrl or Alt modifier (Shift alone is rejected).
// - Win modifier is rejected (Windows reserves Win+W, Win+N, etc.).
// - Must have a single valid main key.
pub fn parse_shortcut(s: &str) -> Option<(u32, u32)> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut mods = MOD_NOREPEAT;
    let mut has_primary_mod = false;
    let mut key_part = None;

    for &p in &parts {
        if p.eq_ignore_ascii_case("alt") {
            mods |= MOD_ALT;
            has_primary_mod = true;
        } else if p.eq_ignore_ascii_case("ctrl") || p.eq_ignore_ascii_case("control") {
            mods |= MOD_CONTROL;
            has_primary_mod = true;
        } else if p.eq_ignore_ascii_case("shift") {
            mods |= MOD_SHIFT;
        } else if p.eq_ignore_ascii_case("win") || p.eq_ignore_ascii_case("meta") || p.eq_ignore_ascii_case("super") {
            // Win combinations are rejected for RegisterHotKey
            return None;
        } else if key_part.is_none() {
            key_part = Some(p);
        } else {
            // Multiple non-modifier keys is invalid
            return None;
        }
    }

    // Must contain at least Ctrl or Alt
    if !has_primary_mod {
        return None;
    }

    let key = key_part?;
    let vk = match key {
        k if k.len() == 1 => {
            let c = k.chars().next()?.to_ascii_uppercase();
            if c.is_ascii_alphanumeric() {
                c as u32
            } else {
                return None;
            }
        }
        k if k.eq_ignore_ascii_case("enter") || k.eq_ignore_ascii_case("return") => 0x0D,
        k if k.eq_ignore_ascii_case("space") => 0x20,
        k if k.eq_ignore_ascii_case("tab") => 0x09,
        k if k.eq_ignore_ascii_case("esc") || k.eq_ignore_ascii_case("escape") => 0x1B,
        k if k.len() >= 2 && (k.starts_with('f') || k.starts_with('F')) => {
            let num: u32 = k[1..].parse().ok()?;
            if (1..=12).contains(&num) {
                0x70 + num - 1
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some((mods, vk))
}

// Check duplicate shortcuts
pub fn has_duplicates(keys: &[&str]) -> bool {
    let non_empty: Vec<&str> = keys.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    for (i, &left) in non_empty.iter().enumerate() {
        for &right in &non_empty[(i + 1)..] {
            if left.eq_ignore_ascii_case(right) || parse_shortcut(left).is_some_and(|a| parse_shortcut(right) == Some(a)) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_parser_validation() {
        // Empty / whitespace
        assert_eq!(parse_shortcut(""), None);
        assert_eq!(parse_shortcut("   "), None);

        // Single key without modifier (must be rejected)
        assert_eq!(parse_shortcut("Y"), None);
        assert_eq!(parse_shortcut("Space"), None);
        assert_eq!(parse_shortcut("Enter"), None);

        // Shift only (must be rejected)
        assert_eq!(parse_shortcut("Shift+Y"), None);
        assert_eq!(parse_shortcut("Shift+F5"), None);

        // Win combinations (must be rejected for RegisterHotKey)
        assert_eq!(parse_shortcut("Win+W"), None);
        assert_eq!(parse_shortcut("Win+N"), None);
        assert_eq!(parse_shortcut("Meta+Y"), None);

        // Valid Alt and Ctrl combinations
        assert_eq!(parse_shortcut("Alt+Y"), Some((MOD_NOREPEAT | MOD_ALT, b'Y' as u32)));
        assert_eq!(parse_shortcut("alt+n"), Some((MOD_NOREPEAT | MOD_ALT, b'N' as u32)));
        assert_eq!(parse_shortcut("Ctrl+Shift+F5"), Some((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 0x74)));
        assert_eq!(parse_shortcut("Alt+Space"), Some((MOD_NOREPEAT | MOD_ALT, 0x20)));
        assert_eq!(parse_shortcut("Ctrl+Enter"), Some((MOD_NOREPEAT | MOD_CONTROL, 0x0D)));
    }

    #[test]
    fn shortcut_duplicates() {
        assert!(has_duplicates(&["Alt+Y", "Alt+y"]));
        assert!(has_duplicates(&["Alt+Y", "Alt+N", "Alt+Y"]));
        assert!(has_duplicates(&["Ctrl+Y", "Control+y"]));
        assert!(!has_duplicates(&["Alt+Y", "Alt+N", "Alt+W"]));
        assert!(!has_duplicates(&["Alt+Y", "", ""]));
    }
}
