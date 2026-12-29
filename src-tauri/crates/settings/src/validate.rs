use serde_json::Value;
use crate::data;

// How long done, review and error stay (shared.rs hold): until seen, or whole
// seconds from 3 to 600; the settings offer 8, 30 and 120, and Custom for
// any other (#59; flow.ts holdSecs keeps what is typed within).
const HOLD_SECS: std::ops::RangeInclusive<u64> = 3..=600;

pub(crate) fn is_hold(v: &Value) -> bool {
    v.as_str() == Some("seen") || v.as_u64().is_some_and(|s| HOLD_SECS.contains(&s))
}

// Where her island sits at the top of the screen (zhoupengjie/Wakuwaku#59):
// a top corner, or the top centre (the default). Kept here; placing the
// window by it is island/'s (fit, side_changed), and the page lays the
// island out at the side it is told (anchor.ts, pet:update islandAt).
pub(crate) fn is_island_pos(v: &Value) -> bool {
    matches!(v.as_str(), Some("left" | "center" | "right"))
}

// Where her island is (zhoupengjie/Wakuwaku#105): at the top of the screen
// (the default), or in Windows' own taskbar, along whichever edge that is,
// left as it is (its capsule inside it, embed.rs; "bottom" until 2026-11-07,
// data.rs adopt_island_edge). Placing the window by it is island/'s (fit)
// too, and the page lays the island out along the edge of the screen it is
// told (anchor.ts, pet:update islandEdge).
pub(crate) fn is_island_edge(v: &Value) -> bool {
    matches!(v.as_str(), Some("top" | "taskbar"))
}

pub(crate) fn is_scale(v: &Value) -> bool {
    v.as_f64().is_some_and(|s| data::SCALES.iter().any(|(_, x)| (x - s).abs() < 1e-9))
}

// The taskbar home stands in for Windows' own: elsewhere, only the island.
// The top bar and the dock (split) stand in for Windows' taskbar too.
pub(crate) fn is_display(v: &Value) -> bool {
    v.as_str() == Some("island") || (cfg!(windows) && matches!(v.as_str(), Some("taskbar" | "split")))
}

// The display her home is on (#104): a display's key (screen.rs,
// desk/ key_for), kept while that display is unplugged so she goes
// back to it; "" for Windows' main display.
pub(crate) fn is_home_display(v: &Value) -> bool {
    v.as_str().is_some_and(|k| k.len() <= 64 && !k.chars().any(char::is_control))
}

// The programs' buttons in the order dragged: their keys (paths).
pub(crate) fn is_taskbar_order(v: &Value) -> bool {
    v.as_array().is_some_and(|keys| keys.len() <= 200 && keys.iter().all(|k| k.as_str().is_some_and(|s| s.len() <= 1024)))
}

pub(crate) fn is_notify(v: &Value) -> bool {
    ["waiting", "done", "error"].iter().all(|k| v.get(k).is_some_and(Value::is_boolean))
}

// A list of mail addresses as the Mail page keeps them (mailPictures): in
// lower case, each with an @, no more than an address may be long, and no
// more than a few thousand of them.
pub(crate) fn is_addresses(v: &Value) -> bool {
    v.as_array().is_some_and(|all| {
        all.len() <= 5000 && all.iter().all(|a| a.as_str().is_some_and(|s| s.len() <= 320 && s.contains('@') && !s.chars().any(|c| c.is_uppercase() || c.is_whitespace() || c.is_control())))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // The senders whose letters show their pictures: addresses in lower
    // case, any of them; nothing else.
    #[test]
    fn the_senders_shown_are_addresses() {
        use super::is_addresses;
        assert!(is_addresses(&json!([])));
        assert!(is_addresses(&json!(["enotice@enotice.ieee.org", "张三@例子.中国", "a+b@x.test"])));
        for bad in [json!("a@b.test"), json!(["A@b.test"]), json!(["no-at"]), json!(["a @b.test"]), json!([1]), json!([format!("{}@b.test", "a".repeat(320))])] {
            assert!(!is_addresses(&bad), "{bad}");
        }
        assert!(!is_addresses(&json!(vec!["a@b.test"; 5001])));
    }

    // How long endings stay: until seen, or whole seconds from 3 to 600 (#59).
    #[test]
    fn holds() {
        for ok in [json!("seen"), json!(3), json!(8), json!(30), json!(45), json!(120), json!(600)] {
            assert!(super::is_hold(&ok), "{ok}");
        }
        for bad in [json!(2), json!(601), json!(0), json!(-8), json!(7.5), json!(8.0), json!("x"), json!("8"), json!(null), json!(true)] {
            assert!(!super::is_hold(&bad), "{bad}");
        }
    }

    // Where her island sits: a top corner or the top centre, no other (#59).
    #[test]
    fn island_positions() {
        for ok in ["left", "center", "right"] {
            assert!(super::is_island_pos(&json!(ok)), "{ok}");
        }
        for bad in [json!("centre"), json!("top-left"), json!("bottom-left"), json!("Left"), json!(""), json!(0), json!(null), json!(true)] {
            assert!(!super::is_island_pos(&bad), "{bad}");
        }
    }

    // The edge it is along: the top or the bottom, no other (#105).
    #[test]
    fn island_edges() {
        for ok in ["top", "taskbar"] {
            assert!(super::is_island_edge(&json!(ok)), "{ok}");
        }
        // "bottom" was the word until 2026-11-07: taken as the taskbar on reading the file (data.rs).
        for bad in [json!("left"), json!("right"), json!("bottom"), json!("Taskbar"), json!(""), json!(0), json!(null), json!(true)] {
            assert!(!super::is_island_edge(&bad), "{bad}");
        }
    }
}
