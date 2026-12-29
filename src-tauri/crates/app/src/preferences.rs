//! The parts of a patch she accepts, and which services need to hear.
use std::path::Path;

use serde_json::{json, Map, Value};
use waku_addons as addons;
use waku_desktop::shortcuts;
#[cfg(feature = "mail")]
use waku_mail as mail;
use waku_monitor::{hw, lhm};
use waku_network::proxy;
use waku_settings::{config, data};
use waku_widgets as widgets;
use crate::plugins;

// One mode's island look: its ground (#rrggbb), how solid (20 to 100 %),
// how blurred what is behind (0 to 60 px), its edge, no capsule collapsed;
// each part may be left out (its default), nothing else.
fn is_island_look(v: &Value) -> bool {
    v.is_null()
        || v.as_object().is_some_and(|m| {
            m.iter().all(|(k, v)| match k.as_str() {
                "bg" => v.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())),
                "op" => v.as_u64().is_some_and(|n| (20..=100).contains(&n)),
                "blur" => v.as_u64().is_some_and(|n| n <= 60),
                "edge" => matches!(v.as_str(), Some("line" | "ring" | "none")),
                "bare" => v.is_boolean(),
                _ => false,
            })
        })
}

// The taskbar's layout: { left, center, right }, each a list of its parts
// (island-layout.ts TB_PARTS), none twice and nothing else; one left out goes where
// the default has it.
// "front": the program in front, by its name (the top bar's first, split).
const TASKBAR_PARTS: [&str; 9] = ["her", "start", "apps", "monitor", "tray", "keys", "quick", "clock", "front"];

// A widget put on the taskbar (widgets.ts isEntry): { id, type, of, size,
// name, icon }, its id "w" and up to 15 of a-z 0-9; a widget's or a
// plugin's (of: its id), or a spacer (flex, gap, sep); or several in one
// place (carousel: in turn; stack: the first, the rest opened over it),
// { id, type, items }, 2 to 8 of them, each { type, of, name, icon } as a
// widget's or a plugin's are, none twice.
fn is_taskbar_widget(v: &Value) -> Option<&str> {
    let w = v.as_object()?;
    let id = w.get("id")?.as_str()?;
    let ok_id = id.len() >= 2 && id.len() <= 16 && id.starts_with('w') && id[1..].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let kind = w.get("type")?.as_str()?;
    let of = w.get("of").map(|of| of.as_str().filter(|of| widgets::is_id(of)));
    let ok_of = match kind {
        "widget" | "plugin" => of.is_some_and(|of| of.is_some_and(|of| is_source_of(kind, of))),
        "flex" | "gap" | "sep" | "carousel" | "stack" => of.is_none(),
        _ => false,
    };
    let group = matches!(kind, "carousel" | "stack");
    let ok_items = match w.get("items").and_then(Value::as_array) {
        Some(items) if group => (2..=8).contains(&items.len()) && items.iter().all(is_member) && items.iter().enumerate().all(|(i, m)| !items[..i].iter().any(|x| x["type"] == m["type"] && x["of"] == m["of"])),
        None => !group,
        _ => false,
    };
    let ok_rest = w.iter().all(|(key, v)| match key.as_str() {
        "id" | "type" | "of" | "items" => true,
        "size" => !group && matches!(v.as_str(), Some("S" | "M")),
        "name" => v.as_str().is_some_and(is_name),
        "icon" => v.as_str().is_some_and(|i| widgets::ICONS.contains(&i)),
        _ => false,
    });
    (ok_id && ok_of && ok_items && ok_rest).then_some(id)
}

fn is_name(n: &str) -> bool {
    n.chars().count() <= 40 && !n.chars().any(char::is_control)
}

// A widget by its id, or a plugin she runs: hers, or a third-party one
// installed (its folder there, its manifest good or not: addons/ is_known).
fn is_source_of(kind: &str, of: &str) -> bool {
    match kind {
        "widget" => widgets::is_id(of),
        "plugin" => crate::plugins::PLUGINS.iter().any(|s| s.id == of) || addons::is_known(of),
        _ => false,
    }
}

// One of several in one place: a widget's or a plugin's, as put there alone.
fn is_member(v: &Value) -> bool {
    v.as_object().is_some_and(|m| {
        let kind = m.get("type").and_then(Value::as_str).unwrap_or("");
        m.get("of").and_then(Value::as_str).is_some_and(|of| is_source_of(kind, of))
            && m.iter().all(|(key, v)| match key.as_str() {
                "type" | "of" => true,
                "name" => v.as_str().is_some_and(is_name),
                "icon" => v.as_str().is_some_and(|i| widgets::ICONS.contains(&i)),
                _ => false,
            })
    })
}

// Whether a taskbar layout shows this widget: put there by itself, or its
// plugin's; alone or with others in one place.
pub fn is_on_taskbar(layout: &Value, widget: &str) -> bool {
    let owner = crate::plugins::owner_of(widget);
    let shows = |e: &Value| match (e["type"].as_str(), e["of"].as_str()) {
        (Some("widget"), Some(of)) => of == widget,
        (Some("plugin"), Some(of)) => Some(of) == owner.as_deref(),
        _ => false,
    };
    layout
        .as_object()
        .into_iter()
        .flat_map(|runs| runs.values())
        .filter_map(Value::as_array)
        .flatten()
        .any(|e| shows(e) || e["items"].as_array().is_some_and(|items| items.iter().any(shows)))
}

// The desktop's widgets (deskgrid.ts isEntry, isLayout): up to 32, each
// { id, type, of, size, name, icon, d, at } alone (a widget's or a
// plugin's) or { id, type: "stack", items, size, d, at } several in one, 2
// to 8 as the taskbar's groups have them, or { id, type: "board", name,
// items, folded, d, at } a board (its name 16 characters at most, its tiles
// is_board_tiles); size s, m or l; d the display it
// is on (desk/ key_of: a-z 0-9), at where it stood on each display it has
// been on, 8 at most, { key: [column, row] }. Each id once, each widget or
// plugin once.
fn is_desk_entry(v: &Value) -> bool {
    let Some(e) = v.as_object() else { return false };
    let Some(id) = e.get("id").and_then(Value::as_str) else { return false };
    let ok_id = id.len() >= 2 && id.len() <= 16 && id.starts_with('w') && id[1..].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let is_key = |k: &str| !k.is_empty() && k.len() <= 40 && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let is_cell = |v: &Value| v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(|n| n.as_u64().is_some_and(|n| n <= 255)));
    if e.get("type").and_then(Value::as_str) == Some("board") {
        let ok_rest = e.iter().all(|(key, v)| match key.as_str() {
            "id" | "type" | "items" => true,
            "name" => v.as_str().is_some_and(|n| n.chars().count() <= 16 && !n.chars().any(char::is_control)),
            "folded" => v.is_boolean(),
            "d" => v.as_str().is_some_and(is_key),
            "at" => v.as_object().is_some_and(|at| at.len() <= 8 && at.iter().all(|(k, c)| is_key(k) && is_cell(c))),
            _ => false,
        });
        return ok_id && ok_rest && e.get("items").is_some_and(is_board_tiles);
    }
    let stack = e.get("type").and_then(Value::as_str) == Some("stack");
    let ok_kind = if stack {
        e.get("of").is_none()
            && e.get("items").and_then(Value::as_array).is_some_and(|items| (2..=8).contains(&items.len()) && items.iter().all(is_member) && items.iter().enumerate().all(|(i, m)| !items[..i].iter().any(|x| x["type"] == m["type"] && x["of"] == m["of"])))
    } else {
        e.get("items").is_none() && is_member(&json!({ "type": e.get("type"), "of": e.get("of") }))
    };
    let ok_rest = e.iter().all(|(key, v)| match key.as_str() {
        "id" | "type" | "of" | "items" => true,
        "size" => matches!(v.as_str(), Some("s" | "m" | "l")),
        "name" => !stack && v.as_str().is_some_and(is_name),
        "icon" => !stack && v.as_str().is_some_and(|i| widgets::ICONS.contains(&i)),
        "d" => v.as_str().is_some_and(is_key),
        "at" => v.as_object().is_some_and(|at| at.len() <= 8 && at.iter().all(|(k, c)| is_key(k) && is_cell(c))),
        _ => false,
    });
    ok_id && e.contains_key("size") && ok_kind && ok_rest
}

// A board's tiles (deskgrid.ts isBoardEntry): 16 at most, each a member
// with its size and its cell on the board's grid of 8 columns and 4 rows,
// whole on it, none over another, each widget or plugin once.
fn is_board_tiles(v: &Value) -> bool {
    let Some(tiles) = v.as_array() else { return false };
    let span = |s: &str| match s {
        "s" => Some((2, 2)),
        "m" => Some((4, 2)),
        "l" => Some((4, 4)),
        _ => None,
    };
    let mut placed: Vec<(u64, u64, u64, u64)> = Vec::new();
    let mut members: Vec<(&Value, &Value)> = Vec::new();
    for t in tiles {
        let Some(o) = t.as_object() else { return false };
        let Some((w, h)) = o.get("size").and_then(Value::as_str).and_then(span) else { return false };
        let Some([c, r]) = o.get("at").and_then(Value::as_array).and_then(|a| <[Value; 2]>::try_from(a.clone()).ok()) else { return false };
        let (Some(c), Some(r)) = (c.as_u64(), r.as_u64()) else { return false };
        let member: serde_json::Map<String, Value> = o.iter().filter(|(k, _)| !matches!(k.as_str(), "size" | "at")).map(|(k, v)| (k.clone(), v.clone())).collect();
        if c + w > 8 || r + h > 4 || !is_member(&Value::Object(member)) {
            return false;
        }
        if placed.iter().any(|&(pc, pr, pw, ph)| c < pc + pw && pc < c + w && r < pr + ph && pr < r + h) {
            return false;
        }
        let key = (&o["type"], &o["of"]);
        if members.contains(&key) {
            return false;
        }
        placed.push((c, r, w, h));
        members.push(key);
    }
    tiles.len() <= 16
}

pub fn is_desk_layout(v: &Value) -> bool {
    let Some(entries) = v.as_array() else { return false };
    if entries.len() > 32 || !entries.iter().all(is_desk_entry) {
        return false;
    }
    let ids: Vec<&Value> = entries.iter().map(|e| &e["id"]).collect();
    let members: Vec<(Value, Value)> = entries
        .iter()
        .flat_map(|e| match e["items"].as_array() {
            Some(items) => items.iter().map(|m| (m["type"].clone(), m["of"].clone())).collect::<Vec<_>>(),
            None => vec![(e["type"].clone(), e["of"].clone())],
        })
        .collect();
    ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id)) && members.iter().enumerate().all(|(i, m)| !members[..i].contains(m))
}

// Boards kept as combos (the picker's 组合, a board's 存为组合…), checked as
// deskgrid.ts isBoardSets checks them: up to 20, each { id, name, items,
// saved } and nothing else, ids and names each once. id: "s" and 1 to 15 of
// a-z 0-9; name: 1 to 16 characters, none a control character, no space at
// either end (as JavaScript's trim() has them); items: 1 to 16 tiles {
// type, of, size, at } as a board's (is_board_tiles), with no names or
// icons (those are the widgets' own, read as it goes up again); saved: when,
// ms since 1970 (a whole number JavaScript holds exactly).
pub fn is_board_sets(v: &Value) -> bool {
    let Some(list) = v.as_array() else { return false };
    if list.len() > 20 || !list.iter().all(is_board_set) {
        return false;
    }
    list.iter().enumerate().all(|(i, s)| !list[..i].iter().any(|o| o["id"] == s["id"] || o["name"] == s["name"]))
}

fn is_board_set(v: &Value) -> bool {
    const MAX_SAFE: u64 = (1 << 53) - 1;
    let Some(s) = v.as_object() else { return false };
    let id = s.get("id").and_then(Value::as_str).is_some_and(|id| (2..=16).contains(&id.len()) && id.starts_with('s') && id[1..].bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    let name = s.get("name").and_then(Value::as_str).is_some_and(is_set_name);
    let saved = s.get("saved").and_then(Value::as_u64).is_some_and(|ms| ms <= MAX_SAFE);
    let tiles = s.get("items").and_then(Value::as_array).is_some_and(|tiles| !tiles.is_empty() && tiles.iter().all(|t| t.as_object().is_some_and(|t| t.keys().all(|k| matches!(k.as_str(), "type" | "of" | "size" | "at")))));
    let keys = s.keys().all(|k| matches!(k.as_str(), "id" | "name" | "items" | "saved"));
    id && name && saved && tiles && keys && s.get("items").is_some_and(is_board_tiles)
}

// A combo's name (deskgrid.ts isSetName): a board's (16 characters at most,
// no control character: U+0000 to U+001F, U+007F), not blank, and with no
// space at either end, the spaces being those JavaScript's trim() takes off
// (Rust's White_Space less U+0085, and U+FEFF).
fn is_set_name(n: &str) -> bool {
    let space = |c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}';
    !n.is_empty() && n.chars().count() <= 16 && !n.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}') && n.trim_matches(space) == n
}

// Her capsule as a container of widgets (capsule.ts: storedOf and the
// patches it writes): { members, spin }, each of them optional (a turn's
// length is kept on its own before any member is ordered: capsule.ts
// spinPatch). members: up to 64 of { key, mode } and nothing else, each key
// once; key "widget:" or "plugin:" and 1 to 40 of a-z 0-9 _ -; mode turn
// (takes its turn in the closed capsule, 轮播), pin (always at its right end,
// 固定) or open (only in the open island, 展开时). spin: the seconds a turn
// lasts, as widgetSpin (0, 5, 8, 15). The order and the monitor's pin are
// written to widgetOrder and monitor.pin as well, which the widgets read.
pub fn is_capsule(v: &Value) -> bool {
    let Some(c) = v.as_object() else { return false };
    c.iter().all(|(key, v)| match key.as_str() {
        "members" => v.as_array().is_some_and(|list| list.len() <= 64 && list.iter().all(is_capsule_member) && list.iter().enumerate().all(|(i, m)| !list[..i].iter().any(|o| o["key"] == m["key"]))),
        "spin" => matches!(v.as_u64(), Some(0 | 5 | 8 | 15)),
        _ => false,
    })
}

fn is_capsule_member(v: &Value) -> bool {
    let Some(m) = v.as_object() else { return false };
    let key = m.get("key").and_then(Value::as_str).and_then(|k| k.strip_prefix("widget:").or_else(|| k.strip_prefix("plugin:")));
    let key = key.is_some_and(|id| (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'));
    let mode = matches!(m.get("mode").and_then(Value::as_str), Some("turn" | "pin" | "open"));
    key && mode && m.len() == 2
}

// Whether the desktop shows this widget: put there by itself, or its
// plugin's; alone or in a stack.
pub fn is_on_desk(layout: &Value, widget: &str) -> bool {
    let owner = crate::plugins::owner_of(widget);
    let shows = |e: &Value| match (e["type"].as_str(), e["of"].as_str()) {
        (Some("widget"), Some(of)) => of == widget,
        (Some("plugin"), Some(of)) => Some(of) == owner.as_deref(),
        _ => false,
    };
    layout.as_array().into_iter().flatten().any(|e| shows(e) || e["items"].as_array().is_some_and(|items| items.iter().any(shows)))
}

// Put elsewhere than the island: on the desktop, or on the taskbar while
// that is her home. A widget is in one place (the widget design's §7): it
// neither takes turns in the closed island nor stays pinned at its end
// there (island.ts placedOut); the open island lists it all the same.
pub fn is_placed_out(desk: &Value, taskbar: &Value, taskbar_home: bool, widget: &str) -> bool {
    (cfg!(windows) && is_on_desk(desk, widget)) || (taskbar_home && is_on_taskbar(taskbar, widget))
}

// Its runs: the parts each once, and up to 32 widgets, each once.
fn is_taskbar_layout(v: &Value) -> bool {
    let Some(runs) = v.as_object() else { return false };
    let mut seen: Vec<&str> = Vec::new();
    let mut widgets = 0;
    runs.iter().all(|(run, parts)| {
        matches!(run.as_str(), "left" | "center" | "right")
            && parts.as_array().is_some_and(|parts| {
                parts.iter().all(|p| match (p.as_str(), is_taskbar_widget(p)) {
                    (Some(p), _) if TASKBAR_PARTS.contains(&p) && !seen.contains(&p) => {
                        seen.push(p);
                        true
                    }
                    (None, Some(id)) if !seen.contains(&id) && widgets < 32 => {
                        seen.push(id);
                        widgets += 1;
                        true
                    }
                    _ => false,
                })
            })
    })
}

fn is_shortcut_spec(config: &config::Config, key: &str, s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if shortcuts::parse_shortcut(s).is_none() {
        return false;
    }
    let shortcuts = [(config::SHORTCUT_APPROVE, &config.shortcut_approve), (config::SHORTCUT_DENY, &config.shortcut_deny), (config::SHORTCUT_ISLAND, &config.shortcut_island)];
    let all: Vec<String> = shortcuts
        .iter()
        .map(|(k, now)| {
            if k.name() == key {
                s.to_string()
            } else {
                now.as_deref().unwrap_or("").to_string()
            }
        })
        .collect();
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    !shortcuts::has_duplicates(&refs)
}

// What a settings patch may hold, checked: anything else is dropped. Each
// key's check is said where the key is declared (config.rs keys!, `set`);
// a key with none there is not the pages' to set. Those of more than a
// word or a number are below and above (With, Asking).
fn is_ok(dir: &Path, config: &config::Config, key: &str, v: &Value) -> bool {
    use config::HostCheck;
    let Some(check) = config::check_of(key) else { return false };
    check.passes(v, |rule| match rule {
        HostCheck::Pet => is_pet(dir, v),
        HostCheck::Shortcut => is_shortcut(config, key, v),
        HostCheck::WidgetIds => is_widget_ids(v),
        HostCheck::Monitor => is_monitor(v),
        HostCheck::Plugins => crate::plugins::is_ok(v),
        HostCheck::DeskLayout => is_desk_layout(v),
        HostCheck::IslandLooks => is_island_looks(v),
        #[cfg(feature = "mail")]
        HostCheck::MailAgent => mail::agent::is_conf_ok(v),
        #[cfg(feature = "mail")]
        HostCheck::MailProxy => mail::proxy::is_page_way(v),
        #[cfg(not(feature = "mail"))]
        HostCheck::MailAgent | HostCheck::MailProxy => false,
        HostCheck::MonitorSource => hw::is_source(v),
        HostCheck::NetProxy => is_net_proxy(v),
        HostCheck::TaskbarLayout => is_taskbar_layout_or_none(v),
        HostCheck::Capsule => is_capsule(v),
        HostCheck::BoardSets => is_board_sets(v),
        HostCheck::WidgetSizes => is_widget_sizes(v),
    })
}

// A pet there is (hers, a pack's, Codex's).
fn is_pet(dir: &Path, v: &Value) -> bool {
    v.as_str().is_some_and(|id| data::pets(dir).iter().any(|p| p.id == id))
}

fn is_shortcut(config: &config::Config, key: &str, v: &Value) -> bool {
    v.as_str().is_some_and(|s| is_shortcut_spec(config, key, s))
}

// The taskbar's parts in three runs (island-layout.ts tbLayout), each once; or none (the default's).
fn is_taskbar_layout_or_none(v: &Value) -> bool {
    v.is_null() || is_taskbar_layout(v)
}

// Widgets by their ids: those off, their order.
fn is_widget_ids(v: &Value) -> bool {
    v.as_array().is_some_and(|ids| ids.len() <= 64 && ids.iter().all(|id| id.as_str().is_some_and(widgets::is_id)))
}

// Each widget's row in the open island, small or medium, by its id
// (island.ts rowSize).
fn is_widget_sizes(v: &Value) -> bool {
    v.as_object().is_some_and(|m| m.len() <= 64 && m.iter().all(|(id, s)| widgets::is_id(id) && matches!(s.as_str(), Some("S" | "M"))))
}

fn is_monitor(v: &Value) -> bool {
    v.as_object().is_some_and(|m| {
        m.iter().all(|(k, v)| match k.as_str() {
            "cpu" | "mem" | "net" | "battery" | "pin" => v.is_boolean(),
            "every" => v.as_u64().is_some_and(|s| (1..=10).contains(&s)),
            // The hardware's sensors: the built-in ones picked, and
            // LibreHardwareMonitor's.
            _ => hw::is_setting(k, v).or_else(|| lhm::is_setting(k, v)).unwrap_or(false),
        })
    })
}

// Her island's look on the taskbar, by Windows' mode (island.ts
// drawIslandLook): none, or a mode's none, is Windows' own grey.
// And at the top of the screen (island-look.ts lookNow), kept apart:
// none is black, as it always was.
fn is_island_looks(v: &Value) -> bool {
    v.is_null() || v.as_object().is_some_and(|m| m.iter().all(|(mode, look)| matches!(mode.as_str(), "dark" | "light") && is_island_look(look)))
}

// How her requests to the web go (proxy.rs web_ways), mail's too unless it has its own.
fn is_net_proxy(v: &Value) -> bool {
    proxy::Via::of(v).is_some()
}

/// A checked request from the settings page. She applies placement in
/// order before the ordinary keys so she can remember her previous spot.
pub struct Patch {
    pub scale: Option<f64>,
    pub display: Option<String>,
    pub out: Option<bool>,
    pub rest: Map<String, Value>,
    pub dismiss: bool,
    pub sync_plugins: bool,
    pub offline: bool,
    pub net_way: bool,
    pub mail_way: bool,
    pub crash_auto: bool,
    pub island_pos: bool,
    pub home_display: bool,
}

pub fn prepare(dir: &Path, config: &config::Config, patch: &Value, keep_password: impl Fn(Value) -> Value) -> Patch {
    let mut rest = Map::new();
    let (mut scale, mut display, mut out) = (None, None, None);
    for (key, value) in patch.as_object().into_iter().flatten() {
        // The plugins setting is cleaned entry by entry, not refused whole
        // (finding 3): a stale entry is dropped, the good ones (the page
        // sends them all) kept. An empty object (nothing valid) is left
        // alone so it cannot wipe what is stored.
        if key == "plugins" {
            let cleaned = plugins::clean(value);
            if cleaned.as_object().is_some_and(|m| !m.is_empty()) {
                rest.insert("plugins".into(), cleaned);
            }
            continue;
        }
        if !is_ok(dir, config, key, value) {
            continue;
        }
        match key.as_str() {
            "scale" => scale = value.as_f64(),
            "display" => display = value.as_str().map(str::to_string),
            "out" => out = value.as_bool(),
            // LibreHardwareMonitor's password, typed: to the Credential Manager.
            "monitor" => {
                rest.insert(key.clone(), keep_password(value.clone()));
            }
            _ => {
                rest.insert(key.clone(), value.clone());
            }
        }
    }
    let dismiss = rest.get("dnd") == Some(&Value::Bool(true));
    let sync_plugins = rest.contains_key("plugins");
    let offline = rest.contains_key("mailOffline");
    let net_way = rest.contains_key("netProxy");
    let mail_way = rest.contains_key("mailProxy") || net_way;
    let crash_auto = rest.get("crashReports").and_then(Value::as_str) == Some("auto");
    let island_pos = rest.contains_key("islandPos") || rest.contains_key("islandEdge") || rest.contains_key("islandEmbed");
    let home_display = rest.contains_key("homeDisplay");
    Patch { scale, display, out, rest, dismiss, sync_plugins, offline, net_way, mail_way, crash_auto, island_pos, home_display }
}

/// Changes from her own services also go through this path.
pub struct Refresh {
    pub visibility: bool,
    pub top: bool,
    pub monitor: bool,
    pub stow: bool,
    pub shortcuts: bool,
}

impl Refresh {
    pub fn for_patch(patch: &Map<String, Value>) -> Self {
        let touches = |keys: &[&str]| keys.iter().any(|k| patch.contains_key(*k));
        let visibility = touches(&[config::DND.name(), config::DISPLAY.name(), config::OUT.name(), config::HIDE_IN_FULLSCREEN.name(), config::TASKBAR_EDGE.name(), config::TASKBAR_DISPLAYS.name(), config::SPLIT_BAR.name(), config::SPLIT_DOCK.name()]);
        let top = touches(&[config::SETTINGS_PIN.name(), config::SETTINGS_TOP.name()]);
        let monitor = touches(&[config::MONITOR.name(), config::MONITOR_SOURCE.name(), config::WIDGETS_OFF.name()]);
        let stow = touches(&[config::ISLAND_HIDE_UNDER.name()]);
        let shortcuts = touches(&[config::SHORTCUTS_ENABLED.name(), config::SHORTCUT_APPROVE.name(), config::SHORTCUT_DENY.name(), config::SHORTCUT_ISLAND.name(), config::DND.name()]);
        Self { visibility, top, monitor, stow, shortcuts }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn island_looks() {
        assert!(super::is_island_look(&json!(null)));
        assert!(super::is_island_look(&json!({})));
        assert!(super::is_island_look(&json!({ "bg": "#2C2c2c", "op": 62, "blur": 40, "edge": "ring", "bare": true })));
        assert!(!super::is_island_look(&json!({ "bg": "#2c2c2" })));
        assert!(!super::is_island_look(&json!({ "bg": "red" })));
        assert!(!super::is_island_look(&json!({ "op": 10 })));
        assert!(!super::is_island_look(&json!({ "blur": 61 })));
        assert!(!super::is_island_look(&json!({ "edge": "glow" })));
        assert!(!super::is_island_look(&json!({ "bare": 1 })));
        assert!(!super::is_island_look(&json!({ "ink": "light" })));
    }


}

#[cfg(test)]
mod layout_tests {
    use serde_json::json;

    #[test]
    fn taskbar_layouts() {
        assert!(super::is_taskbar_layout(&json!({ "left": ["her"], "center": ["start", "apps"], "right": ["monitor", "tray", "keys", "quick", "clock"] })));
        // The sessions' tags are no part any more (data.rs drops them as it reads).
        assert!(!super::is_taskbar_layout(&json!({ "center": ["start", "apps", "tags"] })));
        assert!(super::is_taskbar_layout(&json!({ "left": ["start", "apps"], "right": ["clock", "her"] })));
        assert!(!super::is_taskbar_layout(&json!({ "left": ["her", "her"] })));
        assert!(!super::is_taskbar_layout(&json!({ "left": ["her"], "right": ["her"] })));
        assert!(!super::is_taskbar_layout(&json!({ "top": ["her"] })));
        assert!(!super::is_taskbar_layout(&json!({ "left": ["desk"] })));
        assert!(!super::is_taskbar_layout(&json!({ "left": "her" })));
        assert!(!super::is_taskbar_layout(&json!(["her"])));
    }

    #[test]
    fn widgets_on_the_taskbar() {
        let ok = |w| super::is_taskbar_layout(&json!({ "right": [w, "clock"] }));
        assert!(ok(json!({ "id": "wa1", "type": "widget", "of": "today", "size": "M" })));
        assert!(ok(json!({ "id": "wa1", "type": "widget", "of": "inbox-x2", "name": "me@example.com", "icon": "mail" })));
        assert!(ok(json!({ "id": "wa1", "type": "plugin", "of": "weather", "size": "S", "icon": "weather" })));
        assert!(ok(json!({ "id": "wa1", "type": "flex" })));
        assert!(ok(json!({ "id": "wa1", "type": "sep" })));
        // Not a plugin she runs; no widget's id; a spacer of something.
        assert!(!ok(json!({ "id": "wa1", "type": "plugin", "of": "nope" })));
        assert!(!ok(json!({ "id": "wa1", "type": "widget" })));
        assert!(!ok(json!({ "id": "wa1", "type": "widget", "of": "Not An Id" })));
        assert!(!ok(json!({ "id": "wa1", "type": "gap", "of": "today" })));
        // Its id, size, icon, name; nothing else.
        assert!(!ok(json!({ "id": "start", "type": "flex" })));
        assert!(!ok(json!({ "id": "w", "type": "flex" })));
        assert!(!ok(json!({ "id": "wa1", "type": "widget", "of": "today", "size": "L" })));
        assert!(!ok(json!({ "id": "wa1", "type": "widget", "of": "today", "icon": "nope" })));
        assert!(!ok(json!({ "id": "wa1", "type": "widget", "of": "today", "name": "x".repeat(41) })));
        assert!(!ok(json!({ "id": "wa1", "type": "flex", "colour": "#fff" })));
        assert!(!ok(json!({ "id": "wa1", "type": "clock" })));
        // Each once, 32 at most.
        assert!(!super::is_taskbar_layout(&json!({ "left": [{ "id": "wa1", "type": "sep" }], "right": [{ "id": "wa1", "type": "sep" }] })));
        let many: Vec<_> = (0..33).map(|i| json!({ "id": format!("w{i}"), "type": "gap" })).collect();
        assert!(!super::is_taskbar_layout(&json!({ "right": many })));
        assert!(super::is_taskbar_layout(&json!({ "right": many[..32] })));
    }

    // Several in one place: a carousel or a stack of 2 to 8 widgets' and
    // plugins', each as one put there alone, none twice; no size of its own.
    #[test]
    fn several_widgets_in_one_place() {
        let ok = |w| super::is_taskbar_layout(&json!({ "right": [w, "clock"] }));
        let today = json!({ "type": "widget", "of": "today", "icon": "today" });
        let stock = json!({ "type": "plugin", "of": "stock", "name": "股票" });
        let mail = json!({ "type": "widget", "of": "inbox-a1", "name": "me@example.com", "icon": "mail" });
        assert!(ok(json!({ "id": "wc1", "type": "carousel", "items": [today, stock] })));
        assert!(ok(json!({ "id": "wc1", "type": "stack", "items": [today, stock, mail] })));
        // One alone, more than eight, the same one twice: not.
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today] })));
        let nine: Vec<_> = (0..9).map(|i| json!({ "type": "widget", "of": format!("w{i}") })).collect();
        assert!(!ok(json!({ "id": "wc1", "type": "carousel", "items": nine })));
        assert!(ok(json!({ "id": "wc1", "type": "carousel", "items": nine[..8] })));
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today, today] })));
        // A member as a widget alone is, nothing else: no spacer, no size, no id.
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today, { "type": "sep" }] })));
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today, { "type": "plugin", "of": "nope" }] })));
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today, { "type": "widget", "of": "tokens", "size": "M" }] })));
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "items": [today, { "id": "wd", "type": "widget", "of": "tokens" }] })));
        // The group: items and no of, no size; items only on a group.
        assert!(!ok(json!({ "id": "wc1", "type": "stack" })));
        assert!(!ok(json!({ "id": "wc1", "type": "stack", "of": "today", "items": [today, stock] })));
        assert!(!ok(json!({ "id": "wc1", "type": "carousel", "size": "M", "items": [today, stock] })));
        assert!(!ok(json!({ "id": "wc1", "type": "widget", "of": "tokens", "items": [today, stock] })));
        // What it holds is on the taskbar.
        let layout = json!({ "right": [{ "id": "wc1", "type": "stack", "items": [today, stock] }, "clock"] });
        assert!(super::is_on_taskbar(&layout, "today") && super::is_on_taskbar(&layout, "stock-nvda"));
        assert!(!super::is_on_taskbar(&layout, "tokens"));
    }

    #[test]
    fn what_the_taskbar_shows() {
        let layout = json!({ "left": ["her"], "right": [{ "id": "wa", "type": "widget", "of": "tokens" }, { "id": "wb", "type": "plugin", "of": "stock" }, "clock"] });
        assert!(super::is_on_taskbar(&layout, "tokens"));
        assert!(super::is_on_taskbar(&layout, "stock-aapl"));
        assert!(!super::is_on_taskbar(&layout, "today"));
        assert!(!super::is_on_taskbar(&layout, "weather"));
        assert!(!super::is_on_taskbar(&json!(null), "tokens"));
    }

    // The desktop's widgets, as deskgrid.ts isLayout has them.
    #[test]
    fn desk_layouts() {
        let ok = |v: serde_json::Value| super::is_desk_layout(&v);
        assert!(ok(json!([])));
        assert!(ok(json!([
            { "id": "wa", "type": "widget", "of": "weather", "size": "m", "d": "d0a1b2c3d4e5f", "at": { "d0a1b2c3d4e5f": [3, 0], "d1": [0, 2] } },
            { "id": "wb", "type": "plugin", "of": "stock", "size": "l", "name": "股票", "icon": "chart" },
            { "id": "ws", "type": "stack", "size": "s", "items": [{ "type": "widget", "of": "monitor" }, { "type": "widget", "of": "countdown", "name": "倒计时" }] }
        ])));
        let bad = [
            json!({}),
            json!([{ "id": "wa", "type": "widget", "of": "weather", "size": "S" }]),
            json!([{ "id": "wa", "type": "widget", "of": "weather" }]),
            json!([{ "id": "Wa", "type": "widget", "of": "weather", "size": "s" }]),
            json!([{ "id": "wa", "type": "widget", "of": "weather", "size": "s", "d": "D1" }]),
            json!([{ "id": "wa", "type": "widget", "of": "weather", "size": "s", "at": { "d1": [1, 256] } }]),
            json!([{ "id": "wa", "type": "widget", "of": "weather", "size": "s", "at": { "d1": [1] } }]),
            json!([{ "id": "wa", "type": "widget", "of": "weather", "size": "s", "x": 1 }]),
            json!([{ "id": "wa", "type": "plugin", "of": "nope", "size": "s" }]),
            json!([{ "id": "wa", "type": "carousel", "size": "s", "items": [{ "type": "widget", "of": "a" }, { "type": "widget", "of": "b" }] }]),
            json!([{ "id": "ws", "type": "stack", "size": "s", "items": [{ "type": "widget", "of": "a" }] }]),
            json!([{ "id": "ws", "type": "stack", "size": "s", "items": [{ "type": "widget", "of": "a" }, { "type": "widget", "of": "a" }] }]),
            json!([{ "id": "ws", "type": "stack", "size": "s", "name": "x", "items": [{ "type": "widget", "of": "a" }, { "type": "widget", "of": "b" }] }]),
            json!([{ "id": "wa", "type": "widget", "of": "a", "size": "s" }, { "id": "wa", "type": "widget", "of": "b", "size": "s" }]),
            json!([{ "id": "wa", "type": "widget", "of": "a", "size": "s" }, { "id": "ws", "type": "stack", "size": "s", "items": [{ "type": "widget", "of": "a" }, { "type": "widget", "of": "b" }] }]),
        ];
        for b in bad {
            assert!(!ok(b.clone()), "{b}");
        }
        assert!(!ok(serde_json::Value::Array((0..33).map(|i| json!({ "id": format!("w{i}"), "type": "widget", "of": format!("x{i}"), "size": "s" })).collect())));
        // Boards: their tiles on their grid of 8 by 4, none over another.
        assert!(ok(json!([{ "id": "wb", "type": "board", "name": "行情", "folded": true, "d": "d1", "at": { "d1": [1, 1] }, "items": [
            { "type": "widget", "of": "monitor", "size": "m", "at": [0, 0] },
            { "type": "plugin", "of": "stock", "size": "l", "at": [4, 0] },
            { "type": "widget", "of": "today", "size": "s", "at": [0, 2], "name": "今天" }
        ] }, { "id": "wa", "type": "widget", "of": "weather", "size": "s" }])));
        assert!(ok(json!([{ "id": "wb", "type": "board", "items": [] }])));
        let tiles = |items: serde_json::Value| json!([{ "id": "wb", "type": "board", "items": items }]);
        let bad_boards = [
            tiles(json!([{ "type": "widget", "of": "a", "size": "s", "at": [0, 0] }, { "type": "widget", "of": "b", "size": "s", "at": [1, 1] }])),
            tiles(json!([{ "type": "widget", "of": "a", "size": "m", "at": [5, 0] }])),
            tiles(json!([{ "type": "widget", "of": "a", "size": "l", "at": [0, 1] }])),
            tiles(json!([{ "type": "widget", "of": "a", "size": "s" }])),
            tiles(json!([{ "type": "widget", "of": "a", "size": "s", "at": [0, 0], "x": 1 }])),
            tiles(json!([{ "type": "widget", "of": "a", "size": "s", "at": [0, 0] }, { "type": "widget", "of": "a", "size": "s", "at": [2, 0] }])),
            tiles(json!((0..17).map(|i| json!({ "type": "widget", "of": format!("t{i}"), "size": "s", "at": [0, 0] })).collect::<Vec<_>>())),
            json!([{ "id": "wb", "type": "board", "items": [], "name": "一二三四五六七八九十一二三四五六七" }]),
            json!([{ "id": "wb", "type": "board", "items": [], "size": "s" }]),
            json!([{ "id": "wb", "type": "board", "items": [], "folded": 1 }]),
            json!([{ "id": "wb", "type": "board" }]),
            json!([{ "id": "wb", "type": "board", "items": [{ "type": "widget", "of": "a", "size": "s", "at": [0, 0] }] }, { "id": "wa", "type": "widget", "of": "a", "size": "s" }]),
        ];
        for b in bad_boards {
            assert!(!ok(b.clone()), "{b}");
        }
        // What it shows.
        let layout = json!([{ "id": "wa", "type": "widget", "of": "monitor", "size": "m" }, { "id": "ws", "type": "stack", "size": "s", "items": [{ "type": "plugin", "of": "stock" }, { "type": "widget", "of": "today" }] }]);
        assert!(super::is_on_desk(&layout, "monitor"));
        assert!(super::is_on_desk(&layout, "stock-aapl"));
        assert!(super::is_on_desk(&layout, "today"));
        assert!(!super::is_on_desk(&layout, "weather"));
        assert!(!super::is_on_desk(&json!(null), "monitor"));
        // In a board.
        assert!(super::is_on_desk(&json!([{ "id": "wb", "type": "board", "items": [{ "type": "widget", "of": "weather", "size": "s", "at": [0, 0] }] }]), "weather"));
    }

    // Boards kept as combos, as deskgrid.ts isBoardSets has them (the same
    // edges as test/deskboard.test.js).
    #[test]
    fn board_sets() {
        let ok = |v: serde_json::Value| super::is_board_sets(&v);
        let t1 = json!([{ "type": "widget", "of": "today", "size": "m", "at": [0, 0] }, { "type": "plugin", "of": "weather", "size": "s", "at": [4, 0] }]);
        let set = |id: &str, name: &str, items: &serde_json::Value| json!({ "id": id, "name": name, "items": items, "saved": 1 });
        let one = json!([t1[1].clone()]);
        assert!(ok(json!([set("s1", "写代码", &t1), set("s2", "摸鱼", &one)])));
        assert!(ok(json!([])));
        assert!(ok(json!([{ "id": "s0a1b2c3d4e5f6g7", "name": "一二三四五六七八九十一二三四五六", "items": t1, "saved": 9_007_199_254_740_991u64 }])));
        let named = |name: &str| ok(json!([set("s1", name, &t1)]));
        assert!(named("行 情"));
        for bad in ["", " 前后有空格 ", "前有\u{3000}", "\u{feff}前", "一二三四五六七八九十一二三四五六七", "换\n行", "删\u{7f}"] {
            assert!(!named(bad), "{bad:?}");
        }
        let with = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut s = set("s1", "写代码", &t1);
            f(&mut s);
            ok(json!([s]))
        };
        let bad: [&dyn Fn(&mut serde_json::Value); 13] = [
            &|s| s["id"] = json!("x1"),
            &|s| s["id"] = json!("s"),
            &|s| s["id"] = json!("sA1"),
            &|s| s["id"] = json!("s0123456789abcdef"),
            &|s| s["items"] = json!([]),
            &|s| s["items"][0]["name"] = json!("今天"),
            &|s| s["items"][1]["icon"] = json!("weather"),
            &|s| s["items"][1]["at"] = json!([2, 0]),
            &|s| s["items"][1]["of"] = json!("today"),
            &|s| s["extra"] = json!(1),
            &|s| s["saved"] = json!(-1),
            &|s| s["saved"] = json!(1.5),
            &|s| s["saved"] = json!(9_007_199_254_740_992u64),
        ];
        for (i, f) in bad.iter().enumerate() {
            assert!(!with(*f), "case {i}");
        }
        assert!(!with(&|s| {
            s.as_object_mut().unwrap().remove("saved");
        }));
        // Ids and names once; twenty at most.
        assert!(!ok(json!([set("s1", "写代码", &t1), set("s1", "摸鱼", &t1)])));
        assert!(!ok(json!([set("s1", "写代码", &t1), set("s2", "写代码", &t1)])));
        let many = |n: usize| serde_json::Value::Array((0..n).map(|i| set(&format!("s{i}"), &format!("组合 {i}"), &t1)).collect());
        assert!(ok(many(20)));
        assert!(!ok(many(21)));
        assert!(!ok(json!({})));
        assert!(!ok(json!([null])));
    }

    // Her capsule, as capsule.ts storedOf and its patches have it.
    #[test]
    fn capsules() {
        let ok = |v: serde_json::Value| super::is_capsule(&v);
        assert!(ok(json!({ "members": [{ "key": "widget:monitor", "mode": "pin" }, { "key": "plugin:weather", "mode": "turn" }, { "key": "widget:mail-a_1", "mode": "open" }], "spin": 8 })));
        assert!(ok(json!({ "members": [] })));
        // A turn's length alone (capsule.ts spinPatch before any order), or nothing.
        assert!(ok(json!({ "spin": 0 })));
        assert!(ok(json!({})));
        let long = "a".repeat(40);
        assert!(ok(json!({ "members": [{ "key": format!("widget:{long}"), "mode": "turn" }] })));
        let bad = [
            json!(null),
            json!([]),
            json!({ "members": [{ "key": "widget:a", "mode": "x" }] }),
            json!({ "members": [{ "key": "bad", "mode": "turn" }] }),
            json!({ "members": [{ "key": "widget:", "mode": "turn" }] }),
            json!({ "members": [{ "key": "script:a", "mode": "turn" }] }),
            json!({ "members": [{ "key": "widget:A", "mode": "turn" }] }),
            json!({ "members": [{ "key": "widget:a.b", "mode": "turn" }] }),
            json!({ "members": [{ "key": format!("widget:{long}a"), "mode": "turn" }] }),
            json!({ "members": [{ "key": "widget:b", "mode": "turn" }, { "key": "widget:b", "mode": "pin" }] }),
            json!({ "members": [{ "key": "widget:a", "mode": "turn", "x": 1 }] }),
            json!({ "members": [{ "key": "widget:a" }] }),
            json!({ "members": "widget:a" }),
            json!({ "spin": 7 }),
            json!({ "spin": "8" }),
            json!({ "spin": 8, "order": [] }),
        ];
        for b in bad {
            assert!(!ok(b.clone()), "{b}");
        }
        let many = |n: usize| json!({ "members": (0..n).map(|i| json!({ "key": format!("widget:w{i}"), "mode": "turn" })).collect::<Vec<_>>() });
        assert!(ok(many(64)));
        assert!(!ok(many(65)));
    }

    // A widget in one place: on the desktop, or on the taskbar while that is
    // her home, it is out of the island (not pinned there either).
    #[test]
    fn a_widget_in_one_place() {
        let desk = json!([{ "id": "wa", "type": "widget", "of": "monitor", "size": "m" }]);
        let bar = json!({ "left": ["her"], "center": ["start", "apps"], "right": [{ "id": "w1", "type": "widget", "of": "today", "size": "S" }, "tray", "clock"] });
        assert_eq!(super::is_placed_out(&desk, &bar, false, "monitor"), cfg!(windows));
        assert!(super::is_placed_out(&json!([]), &bar, true, "today"));
        // The taskbar not her home: its layout is not there to show it.
        assert!(!super::is_placed_out(&json!([]), &bar, false, "today"));
        assert!(!super::is_placed_out(&desk, &bar, true, "weather"));
    }
}
