// Plugins in the island, the first kind: widgets. Each is a few words a
// script keeps up to date there (or the pet herself, for the built-in ones),
// shown only while no session needs you: sessions always come first.
//
//   POST /widget { id, label, value?, detail?, icon?, color?, ttl?, nudge? }
//     id     a-z 0-9 _ -, up to 40; the same id again replaces it
//     label  up to 40 characters; value up to 24
//     detail what its larger sizes show (detail_of): { sizes, series, rows,
//            extra }; a string is its extra, up to 24, shown after the value
//            in the open island (the weather's range for the day), as before
//     icon   one of ICONS, else a dot
//     color  #rgb or #rrggbb, for the value
//     ttl    how long (s) it stays without a new one: 300 by default, 10 to 86400
//     nudge  true, or a few words: the island opens for it once, if nothing
//            else wants you; once a minute at most, per widget
//     private  true: the label (and the nudge's words) are kept off screen
//            while the specifics are (the details setting off); the value,
//            like "3 封未读", still shows
//   POST /widget { id, remove: true }
//
// A plugin of hers (plugins.rs) posts the same, and may add buttons to its
// detail (actions: what is playing has previous, play or pause, next),
// drawn on its cards and pressed back to it (plugins::act); a script's
// (nobody to press them back to) are dropped.
//
// Built in (texts as { key, vars } for the page to say in her language):
//   monitor  the machine: CPU, memory, the network's pace, the battery, each
//            on or off ("monitor" setting), read every 1 to 10 seconds, and
//            the hardware's sensors picked, Windows' own (hw.rs) or
//            LibreHardwareMonitor's (lhm.rs), by "monitorSource";
//            its value is { parts: [{ icon, text, kind?, warn? }] }, shown as
//            icon and number
//   today    turns today, how long the agents worked, approvals given on her
//            (Antigravity's never come to her)
//   tokens   today's tokens, Claude Code's, Codex's, Antigravity's, omp's, DSH's and Reasonix's (tokens.rs)
//
// Hers too, never expiring and never a script's: each mail account's
// (mail.rs, "inbox-<id>"). And a third-party plugin's (addons/, "<id>"
// and "<id>_<sub>"), checked as a script's, kept while it runs.
use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};

pub const ICONS: [&str; 26] = [
    "cpu", "weather", "note", "calendar", "bell", "stock", "today", "clock", "mail", "music", "code", "star", "dot", "chart", "battery", "timer", "flag", "server",
    "check", "terminal", "coin", "gauge", "memory", "down", "up", "bolt",
];
// The built-in ones: id, icon, colour.
pub const BUILT_IN: [(&str, &str, &str); 3] = [("today", "today", "#34d27b"), ("tokens", "code", "#ff9f0a"), ("monitor", "gauge", "#5e9bff")];
const MAX_SCRIPTED: usize = 32;
// A plugin's view (tier 2), as JSON, at most.
const VIEW: usize = 32 * 1024;
const DEFAULT_TTL: u64 = 300;
const NUDGE_EVERY_MS: u64 = 60_000;

pub struct Widget {
    pub id: String,
    label: Value,
    value: Value,
    // What its larger sizes show (detail_of), or null.
    detail: Value,
    icon: String,
    color: String,
    // When it goes, if no new one comes (ms); never, for the built-in ones.
    until: Option<u64>,
    at: u64,
    private: bool,
    // A third-party plugin's (addons/): kept while it runs, gone as it
    // stops; and what it gave for its own view (tier 2), with its revision
    // (the pages see the number alone, and ask for the view as it changes:
    // addons/ addon_view), none for one whose plugin has no view.html.
    addon: bool,
    view: Value,
    view_rev: Option<u64>,
    // Its plugin's own picture for its icon (an .svg in its folder, by her
    // scheme), where it gave none of hers: the pages draw it in one colour.
    picture: Option<String>,
}

#[derive(Default)]
pub struct Widgets {
    // In the order first seen; the built-in ones first.
    list: Vec<Widget>,
    nudged: HashMap<String, u64>,
    // The last revision given a plugin's view (view_rev), counting up.
    view_revs: u64,
}

fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn is_color(c: &str) -> bool {
    let hex = c.strip_prefix('#').unwrap_or("");
    matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

// --- A widget's detail: what its larger sizes show ----------------------------------
// A widget is small (its icon and value) at least; its detail says which
// sizes it has and gives them more to show (the page draws them,
// wcards.ts):
//   sizes   some of "s", "m", "l", in that order
//   series  { points: [n…], unit, hi?, lo? }: a curve or bars, the last
//           POINTS points kept
//   rows    a list, ROWS at most, each an object of its words: who or what
//           (from, code, name, when, price, change, value, unit, kind, icon:
//           NAME characters each), what about (subject, text: SUBJECT), when
//           (at, ms) and a small curve of its own (points)
//   extra   a few words more (EXTRA): under the value, after it in a line
// So a script cannot swell the island: anything else is dropped, longer
// words cut with "…". A string, as scripts sent before (the weather's range
// for the day), is the extra.
const POINTS: usize = 120;
const ROWS: usize = 12;
const NAME: usize = 16;
const SUBJECT: usize = 60;
const EXTRA: usize = 24;
const ROW_NAMES: [&str; 10] = ["from", "code", "name", "when", "price", "change", "value", "unit", "kind", "icon"];
const ROW_SUBJECTS: [&str; 2] = ["subject", "text"];
// A widget's buttons (a plugin of hers alone): ACTIONS at most, each an id
// (as plugins::act takes it: a-z 0-9 -, 16 at most, a letter first), its
// icon (one of ACTION_ICONS, drawn by the pages as Windows draws them), and
// off (true: greyed, nothing to press: a player with no previous).
const ACTIONS: usize = 4;
const ACTION_ICONS: [&str; 5] = ["play", "pause", "prev", "next", "stop"];

// Words cut to max characters, the last of them "…" when cut.
fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// Words, or a number as words (a price sent as one).
fn words_of(v: &Value, max: usize) -> Option<String> {
    let s = match v {
        Value::String(s) => cut(s, max),
        Value::Number(n) => cut(&n.to_string(), max),
        _ => return None,
    };
    (!s.is_empty()).then_some(s)
}

// The buttons of a plugin's widget, checked: those that will do, ACTIONS
// at most, in their order; none, null.
pub fn actions_of(v: Option<&Value>) -> Value {
    let Some(list) = v.and_then(Value::as_array) else { return Value::Null };
    let is_action = |id: &str| !id.is_empty() && id.len() <= 16 && id.starts_with(|c: char| c.is_ascii_lowercase()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let kept: Vec<Value> = list
        .iter()
        .filter_map(|a| {
            let id = a.get("id")?.as_str().filter(|id| is_action(id))?;
            let icon = a.get("icon")?.as_str().filter(|i| ACTION_ICONS.contains(i))?;
            let mut out = json!({ "id": id, "icon": icon });
            if a.get("off") == Some(&Value::Bool(true)) {
                out["off"] = json!(true);
            }
            Some(out)
        })
        .take(ACTIONS)
        .collect();
    if kept.is_empty() {
        Value::Null
    } else {
        Value::Array(kept)
    }
}

// Numbers alone, finite, the last POINTS of them.
fn points_of(v: &Value) -> Option<Value> {
    let all: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect();
    (!all.is_empty()).then(|| json!(all[all.len().saturating_sub(POINTS)..]))
}

fn finite(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|n| n.is_finite())
}

// A detail as sent, checked and cut: an object of what is good in it, or
// null for none.
pub fn detail_of(v: Option<&Value>) -> Value {
    let Some(v) = v else { return Value::Null };
    if v.is_string() {
        return words_of(v, EXTRA).map_or(Value::Null, |extra| json!({ "extra": extra }));
    }
    let Some(o) = v.as_object() else { return Value::Null };
    let mut out = serde_json::Map::new();
    if let Some(sizes) = o.get("sizes").and_then(Value::as_array) {
        let list: Vec<&str> = ["s", "m", "l"].into_iter().filter(|z| sizes.iter().any(|s| s.as_str() == Some(z))).collect();
        if !list.is_empty() {
            out.insert("sizes".into(), json!(list));
        }
    }
    if let Some(s) = o.get("series").and_then(Value::as_object) {
        if let Some(points) = s.get("points").and_then(points_of) {
            let mut series = serde_json::Map::new();
            series.insert("points".into(), points);
            if let Some(unit) = s.get("unit").and_then(|u| words_of(u, NAME)) {
                series.insert("unit".into(), json!(unit));
            }
            for k in ["hi", "lo"] {
                if let Some(n) = finite(s.get(k)) {
                    series.insert(k.into(), json!(n));
                }
            }
            out.insert("series".into(), Value::Object(series));
        }
    }
    if let Some(rows) = o.get("rows").and_then(Value::as_array) {
        let rows: Vec<Value> = rows
            .iter()
            .filter_map(Value::as_object)
            .map(|r| {
                let mut row = serde_json::Map::new();
                for (key, v) in r {
                    let kept = match key.as_str() {
                        k if ROW_NAMES.contains(&k) => words_of(v, NAME).map(Value::from),
                        k if ROW_SUBJECTS.contains(&k) => words_of(v, SUBJECT).map(Value::from),
                        "at" => finite(Some(v)).filter(|n| *n >= 0.0).map(|n| json!(n.round() as u64)),
                        "points" => points_of(v),
                        _ => None,
                    };
                    if let Some(kept) = kept {
                        row.insert(key.clone(), kept);
                    }
                }
                Value::Object(row)
            })
            .filter(|r| r.as_object().is_some_and(|r| !r.is_empty()))
            .take(ROWS)
            .collect();
        if !rows.is_empty() {
            out.insert("rows".into(), Value::Array(rows));
        }
    }
    if let Some(extra) = o.get("extra").and_then(|e| words_of(e, EXTRA)) {
        out.insert("extra".into(), json!(extra));
    }
    if out.is_empty() {
        Value::Null
    } else {
        Value::Object(out)
    }
}

// What a script sent, checked.
pub struct Put {
    pub id: String,
    // The words to open the island with, when it asked to.
    pub nudge: Option<String>,
}

impl Widgets {
    // A widget from a script: Err with why, when it will not do.
    pub fn put(&mut self, v: &Value, now: u64) -> Result<Put, &'static str> {
        self.put_from(v, now, false)
    }

    // The same from a plugin of hers (plugins.rs), whose buttons are kept
    // (may_act); a script's are not.
    pub fn put_from(&mut self, v: &Value, now: u64, may_act: bool) -> Result<Put, &'static str> {
        let s = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or("");
        let id = s("id");
        if !is_id(id) {
            return Err("id: a-z 0-9 _ -, up to 40");
        }
        if BUILT_IN.iter().any(|b| b.0 == id) || self.list.iter().any(|w| w.id == id && w.until.is_none()) {
            return Err("id: taken by a built-in widget");
        }
        if v.get("remove").and_then(Value::as_bool) == Some(true) {
            self.list.retain(|w| w.id != id);
            return Ok(Put { id: id.into(), nudge: None });
        }
        let label = clip(s("label"), 40);
        if label.is_empty() {
            return Err("label: some words, up to 40");
        }
        let ttl = v.get("ttl").and_then(Value::as_u64).unwrap_or(DEFAULT_TTL).clamp(10, 86_400);
        let widget = made(v, id, label, Some(now + ttl * 1000), now, may_act);
        let scripted = self.list.iter().filter(|w| w.until.is_some()).count();
        match self.list.iter_mut().find(|w| w.id == id) {
            Some(old) => *old = widget,
            None if scripted >= MAX_SCRIPTED => return Err("too many widgets: 32 at most"),
            None => self.list.push(widget),
        }
        let nudge = match v.get("nudge") {
            Some(Value::Bool(true)) => Some(String::new()),
            Some(Value::String(words)) if !words.trim().is_empty() => Some(clip(words, 60)),
            _ => None,
        };
        // Once a minute at most, per widget.
        let nudge = nudge.filter(|_| self.nudged.get(id).is_none_or(|&t| now.saturating_sub(t) >= NUDGE_EVERY_MS));
        if nudge.is_some() {
            self.nudged.insert(id.into(), now);
        }
        Ok(Put { id: id.into(), nudge })
    }

    // A third-party plugin's widget (addons/; its id `<plugin>` or
    // `<plugin>_<sub>`), checked as a script's is, its label the plugin's
    // name when none is given. No time to live: it stays while the plugin
    // runs, and goes as it stops (remove_addons). What it gives for its own
    // view (tier 2) is kept, up to VIEW bytes of JSON; drawn by its plugin's
    // view.html (has_view) once it gives one, a new revision each time it
    // changes. Never a nudge: that is waku.notify's, by its permission.
    // picture: its manifest's .svg for an icon (sent as iconUrl), for one
    // that gives none of hers.
    pub fn put_addon(&mut self, id: &str, v: &Value, name: &str, picture: Option<String>, has_view: bool, now: u64) -> Result<(), &'static str> {
        if !is_id(id) {
            return Err("id: a-z 0-9 _ -, up to 40");
        }
        if BUILT_IN.iter().any(|b| b.0 == id) || self.list.iter().any(|w| w.id == id && w.until.is_none() && !w.addon) {
            return Err("id: taken by a built-in widget");
        }
        let given = clip(v.get("label").and_then(Value::as_str).unwrap_or(""), 40);
        let label = if given.is_empty() { clip(name, 40) } else { given };
        if label.is_empty() {
            return Err("label: some words, up to 40");
        }
        let view = v.get("view").cloned().unwrap_or(Value::Null);
        if view.to_string().len() > VIEW {
            return Err("view: up to 32 KB of JSON");
        }
        let made = made(v, id, label, None, now, false);
        let picture = picture.filter(|_| made.icon == "dot");
        let before = self.list.iter().find(|w| w.id == id && w.addon).map(|w| (&w.view, w.view_rev));
        let view_rev = match before {
            _ if !has_view || view.is_null() => None,
            Some((old, Some(rev))) if *old == view => Some(rev),
            _ => {
                self.view_revs += 1;
                Some(self.view_revs)
            }
        };
        let widget = Widget { addon: true, view, view_rev, picture, ..made };
        match self.list.iter_mut().find(|w| w.id == id) {
            Some(old) => *old = widget,
            None => self.list.push(widget),
        }
        Ok(())
    }

    // How many widgets a plugin has up (`mine`: its ids).
    pub fn addons_of(&self, mine: impl Fn(&str) -> bool) -> usize {
        self.list.iter().filter(|w| w.addon && mine(&w.id)).count()
    }

    // Whether this id is a plugin's widget up now (addon): a script's POST
    // /widget is turned away only for one of these, not for any id that
    // begins like a plugin's (finding 11).
    pub fn is_addon(&self, id: &str) -> bool {
        self.list.iter().any(|w| w.addon && w.id == id)
    }

    // The ids of a plugin's widgets up now (`mine`: its ids): the subs it has
    // actually made, for recording and for cleaning its places on uninstall.
    pub fn addon_ids(&self, mine: impl Fn(&str) -> bool) -> Vec<String> {
        self.list.iter().filter(|w| w.addon && mine(&w.id)).map(|w| w.id.clone()).collect()
    }

    // Plugins' widgets gone with them (stopped, taken away). True when any were there.
    pub fn remove_addons(&mut self, gone: impl Fn(&str) -> bool) -> bool {
        let before = self.list.len();
        self.list.retain(|w| !(w.addon && gone(&w.id)));
        self.list.len() != before
    }

    // What a plugin's widget gave for its own view (tier 2), if it is up.
    pub fn view_of(&self, id: &str) -> Option<Value> {
        self.list.iter().find(|w| w.id == id && w.addon).map(|w| w.view.clone())
    }

    // The same, with its revision, for a widget drawn by its plugin's view
    // (its plugin has one, and it gave a view).
    pub fn view_shown(&self, id: &str) -> Option<(Value, u64)> {
        self.list.iter().find(|w| w.id == id && w.addon).and_then(|w| Some((w.view.clone(), w.view_rev?)))
    }

    // Whether a widget may open the island now, by the same once a minute a
    // script's nudge has (put); counted from now when it may.
    pub fn may_nudge(&mut self, id: &str, now: u64) -> bool {
        let may = self.nudged.get(id).is_none_or(|&t| now.saturating_sub(t) >= NUDGE_EVERY_MS);
        if may {
            self.nudged.insert(id.into(), now);
        }
        may
    }

    // A built-in widget's words, now. True when they changed.
    pub fn set_built_in(&mut self, id: &str, value: Value, now: u64) -> bool {
        let detail = self.list.iter().find(|w| w.id == id).map_or(Value::Null, |w| w.detail.clone());
        self.set_built_in_with(id, value, detail, now)
    }

    // The same, with what its larger sizes show (its own, not a script's:
    // as it is).
    pub fn set_built_in_with(&mut self, id: &str, value: Value, detail: Value, now: u64) -> bool {
        if let Some(w) = self.list.iter_mut().find(|w| w.id == id) {
            if w.value == value && w.detail == detail {
                return false;
            }
            w.value = value;
            w.detail = detail;
            w.at = now;
            return true;
        }
        let at = self.list.iter().take_while(|w| is_built_in(&w.id)).count();
        self.list.insert(at, Widget { value, detail, at: now, ..built_in(id) });
        true
    }

    // One of hers that is not built in (a mail account's): its words now,
    // and its detail (its newest letters), kept until she takes it away.
    // True when they changed.
    #[allow(clippy::too_many_arguments)]
    pub fn put_owned(&mut self, id: &str, icon: &str, color: &str, label: Value, value: Value, detail: Value, private: bool, now: u64) -> bool {
        let widget = Widget { id: id.into(), label, value, detail, icon: icon.into(), color: color.into(), until: None, at: now, private, addon: false, view: Value::Null, view_rev: None, picture: None };
        match self.list.iter_mut().find(|w| w.id == id) {
            Some(old) if old.label == widget.label && old.value == widget.value && old.color == widget.color && old.detail == widget.detail => false,
            Some(old) => {
                *old = widget;
                true
            }
            None => {
                self.list.push(widget);
                true
            }
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|w| w.id != id);
        self.list.len() != before
    }

    pub fn remove_built_in(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|w| w.id != id);
        self.list.len() != before
    }

    // Those whose script stopped sending go. True when any did.
    pub fn expire(&mut self, now: u64) -> bool {
        let before = self.list.len();
        self.list.retain(|w| w.until.is_none_or(|t| t > now));
        self.list.len() != before
    }

    // A widget's words, and whether they are private.
    pub fn label_of(&self, id: &str) -> Option<(Value, Value, bool)> {
        self.list.iter().find(|w| w.id == id).map(|w| (w.label.clone(), w.value.clone(), w.private))
    }

    // A script's widgets that are gone with it. True when any were there.
    pub fn remove_scripted(&mut self, gone: impl Fn(&str) -> bool) -> bool {
        let before = self.list.len();
        self.list.retain(|w| w.until.is_none() || !gone(&w.id));
        self.list.len() != before
    }

    // All of them, in the order the person put them in (then as first seen),
    // each saying whether it is on and which plugin it comes from (`owner`:
    // one she runs, plugins.rs), which places it when the plugin was placed.
    // The built-in ones not measured (off, or nothing to read yet, like a
    // battery on a desktop) are there too, with no value, so they can be
    // turned on.
    pub fn view(&self, now: u64, off: &[String], order: &[String], owner: &dyn Fn(&str) -> Option<String>) -> Value {
        let unread: Vec<Widget> = BUILT_IN.iter().filter(|b| !self.list.iter().any(|w| w.id == b.0)).map(|b| built_in(b.0)).collect();
        let measured = self.list.iter().take_while(|w| is_built_in(&w.id)).count();
        let all: Vec<&Widget> = self.list[..measured].iter().chain(&unread).chain(&self.list[measured..]).collect();
        let mut all: Vec<(&Widget, Option<String>)> = all.into_iter().map(|w| (w, owner(&w.id))).collect();
        let rank = |(w, of): &(&Widget, Option<String>)| order.iter().position(|o| *o == w.id || Some(o) == of.as_ref()).unwrap_or(usize::MAX);
        all.sort_by_key(|w| rank(w));
        Value::Array(
            all.into_iter()
                .map(|(w, of)| {
                    let mut out = json!({
                        "id": w.id,
                        "label": w.label,
                        "value": w.value,
                        "detail": w.detail,
                        "icon": w.icon,
                        "color": w.color,
                        "builtIn": is_built_in(&w.id),
                        // builtIn, mail (hers, a mail account's), addon (a
                        // third-party plugin's: addons/), or script.
                        "from": if is_built_in(&w.id) { "builtIn" } else if w.addon { "addon" } else if w.until.is_none() { "mail" } else { "script" },
                        "plugin": of,
                        "on": !off.contains(&w.id),
                        "leftMs": w.until.map(|t| t.saturating_sub(now)),
                        "at": w.at,
                        "private": w.private,
                    });
                    // A plugin's own picture for its icon (none for the rest: not sent).
                    if let Some(p) = &w.picture {
                        out["iconUrl"] = json!(p);
                    }
                    // Drawn by its plugin's view: the revision of what it
                    // gave, the view itself asked for as it changes (not
                    // sent with every widget).
                    if let Some(rev) = w.view_rev {
                        out["viewRev"] = json!(rev);
                    }
                    out
                })
                .collect(),
        )
    }
}

fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|b| b.0 == id)
}

// A built-in widget with nothing to say yet.
fn built_in(id: &str) -> Widget {
    let (icon, color) = BUILT_IN.iter().find(|b| b.0 == id).map_or(("dot", ""), |b| (b.1, b.2));
    Widget { id: id.into(), label: json!({ "key": format!("widget.{id}") }), value: Value::Null, detail: Value::Null, icon: icon.into(), color: color.into(), until: None, at: 0, private: false, addon: false, view: Value::Null, view_rev: None, picture: None }
}

// A widget as sent (a script's, a plugin's), its label given: its value,
// detail, icon, colour and privacy checked and cut; its buttons kept in its
// detail where it may have them (may_act: a plugin of hers).
fn made(v: &Value, id: &str, label: String, until: Option<u64>, now: u64, may_act: bool) -> Widget {
    let s = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or("");
    let mut detail = detail_of(v.get("detail"));
    let actions = if may_act { actions_of(v.get("detail").and_then(|d| d.get("actions"))) } else { Value::Null };
    if !actions.is_null() {
        if detail.is_null() {
            detail = json!({});
        }
        detail["actions"] = actions;
    }
    Widget {
        id: id.into(),
        label: json!(label),
        value: json!(clip(s("value"), 24)),
        detail,
        icon: if ICONS.contains(&s("icon")) { s("icon").into() } else { "dot".into() },
        color: if is_color(s("color")) { s("color").into() } else { String::new() },
        until,
        at: now,
        private: v.get("private").and_then(Value::as_bool) == Some(true),
        addon: false,
        view: Value::Null,
        view_rev: None,
        picture: None,
    }
}

// --- Today: what the day has seen ---------------------------------------------------

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Today {
    pub date: String,
    pub turns: u64,
    // Of those, Antigravity's and DeepSeek Harness's: their approvals never come to her.
    pub agy_turns: u64,
    pub worked_ms: u64,
    pub approvals: u64,
    // The turns begun in each hour of the day, local time (the widget's bars).
    pub hours: [u64; 24],
}

impl Today {
    pub fn load(dir: &Path, date: &str) -> Today {
        let saved: Value = std::fs::read_to_string(dir.join("today.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        if saved["date"].as_str() != Some(date) {
            return Today { date: date.into(), ..Today::default() };
        }
        let n = |k: &str| saved[k].as_u64().unwrap_or(0);
        let mut hours = [0; 24];
        for (h, v) in hours.iter_mut().zip(saved["hours"].as_array().into_iter().flatten()) {
            *h = v.as_u64().unwrap_or(0);
        }
        Today { date: date.into(), turns: n("turns"), agy_turns: n("agyTurns"), worked_ms: n("workedMs"), approvals: n("approvals"), hours }
    }

    pub fn save(&self, dir: &Path) {
        let body = json!({ "date": self.date, "turns": self.turns, "agyTurns": self.agy_turns, "workedMs": self.worked_ms, "approvals": self.approvals, "hours": self.hours });
        let _ = std::fs::write(dir.join("today.json"), body.to_string());
    }

    // Turns begun now: counted, and in this hour of the day.
    pub fn begun(&mut self, turns: u64, hour: usize) {
        self.turns += turns;
        self.hours[hour.min(23)] += turns;
    }

    // What its larger sizes show: the turns hour by hour (bars, the page
    // lights the hour it is). Its tokens are the tokens widget's, which the
    // page puts with it.
    pub fn detail(&self) -> Value {
        json!({ "sizes": ["s", "m", "l"], "series": { "points": self.hours, "unit": "turns" } })
    }

    // A new day starts from nothing. True when it did.
    pub fn roll(&mut self, date: &str) -> bool {
        if self.date == date {
            return false;
        }
        *self = Today { date: date.into(), ..Today::default() };
        true
    }

    // Turns, the time as h:mm (under a minute, in seconds: a few short turns
    // are no 0:00), approvals; with Antigravity's or DeepSeek Harness's turns
    // alone, "—" for them.
    pub fn words(&self) -> Value {
        let minutes = self.worked_ms / 60_000;
        let time = match self.worked_ms {
            1..=59_999 => json!({ "key": "widget.todaySeconds", "vars": { "n": (self.worked_ms / 1000).max(1).to_string() } }),
            _ => json!(format!("{}:{:02}", minutes / 60, minutes % 60)),
        };
        let key = if self.turns > 0 && self.agy_turns == self.turns && self.approvals == 0 { "widget.todayValueAgy" } else { "widget.todayValue" };
        json!({ "key": key, "vars": { "turns": self.turns.to_string(), "time": time, "approvals": self.approvals.to_string() } })
    }
}

// Bytes a second, in a few characters: 512B, 8.4K, 80K, 1.2M, 35M, 1.1G.
pub fn rate(bytes_per_sec: f64) -> String {
    let (n, unit) = match bytes_per_sec.max(0.0) {
        b if b >= 1e9 => (b / 1e9, "G"),
        b if b >= 1e6 => (b / 1e6, "M"),
        b if b >= 1e3 => (b / 1e3, "K"),
        b => return format!("{b:.0}B"),
    };
    if n < 10.0 { format!("{n:.1}{unit}") } else { format!("{n:.0}{unit}") }
}

/// The monitor uses twice the normal name limit for a device model.
pub fn device_name(model: &str) -> String {
    cut(model, NAME * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The view without the built-in ones, which are always there.
    fn scripted(view: Value) -> Value {
        Value::Array(view.as_array().unwrap().iter().filter(|w| w["builtIn"] == false).cloned().collect())
    }

    #[test]
    fn a_script_puts_replaces_and_removes_its_widget() {
        let mut w = Widgets::default();
        let put = w.put(&json!({ "id": "weather", "label": "上海 · 多云", "value": "22°", "icon": "weather", "color": "#ffb340" }), 1_000).unwrap();
        assert_eq!((put.id.as_str(), put.nudge), ("weather", None));
        assert_eq!(scripted(w.view(1_000, &[], &[], &|_| None))[0]["detail"], Value::Null, "no detail sent");
        w.put(&json!({ "id": "weather", "label": "上海 · 晴", "value": "24°", "detail": " 14°~22° ", "icon": "nope", "color": "red" }), 2_000).unwrap();
        let view = scripted(w.view(2_000, &[], &[], &|_| None));
        assert_eq!(view.as_array().unwrap().len(), 1);
        assert_eq!((view[0]["label"].as_str(), view[0]["icon"].as_str(), view[0]["color"].as_str()), (Some("上海 · 晴"), Some("dot"), Some("")));
        // A string, as scripts sent it before: the extra.
        assert_eq!(view[0]["detail"], json!({ "extra": "14°~22°" }));
        assert_eq!(view[0]["leftMs"], 300_000);
        w.put(&json!({ "id": "weather", "label": "x", "detail": "一二三四五六七八九十一二三四五六七八九十一二三四五六" }), 2_500).unwrap();
        let extra = scripted(w.view(2_500, &[], &[], &|_| None))[0]["detail"]["extra"].as_str().unwrap().to_string();
        assert_eq!((extra.chars().count(), extra.ends_with('…')), (24, true));
        w.put(&json!({ "id": "weather", "remove": true }), 3_000).unwrap();
        assert!(scripted(w.view(3_000, &[], &[], &|_| None)).as_array().unwrap().is_empty());
    }

    // A third-party plugin's widget (addons/): checked as a script's, its
    // name for a label none is given, no time to live, its own and no
    // script's; gone with it. Its plugin's own picture for an icon goes as
    // iconUrl, only while it gives none of hers.
    #[test]
    fn a_plugins_widget_stays_while_it_runs() {
        let mut w = Widgets::default();
        let picture = || Some("http://wakuplugin.localhost/hello/icon.svg".to_string());
        w.put_addon("hello", &json!({ "value": "3", "icon": "star", "detail": { "sizes": ["s", "m"] }, "view": { "n": 3 } }), "数数", picture(), true, 0).unwrap();
        w.put_addon("hello_two", &json!({ "label": "Two", "value": "x".repeat(30) }), "数数", picture(), true, 0).unwrap();
        let view = scripted(w.view(10_000_000, &[], &[], &|id| (id == "hello" || id.starts_with("hello_")).then(|| "hello".to_string())));
        assert_eq!(view.as_array().unwrap().len(), 2);
        assert_eq!((view[0]["label"].as_str(), view[0]["from"].as_str(), view[0]["plugin"].as_str(), view[0]["leftMs"].is_null()), (Some("数数"), Some("addon"), Some("hello"), true));
        assert_eq!((view[1]["label"].as_str(), view[1]["value"].as_str().map(|v| v.chars().count())), (Some("Two"), Some(24)));
        assert!(view[0].get("view").is_none(), "its view kept here, not sent with every widget");
        assert_eq!((view[0].get("iconUrl"), view[1]["icon"].as_str(), view[1]["iconUrl"].as_str()), (None, Some("dot"), Some("http://wakuplugin.localhost/hello/icon.svg")));
        assert_eq!(w.view_of("hello"), Some(json!({ "n": 3 })));
        // Its view's revision sent in its place; one that gave none, none.
        assert_eq!((view[0]["viewRev"].as_u64(), view[1].get("viewRev")), (Some(1), None));
        assert_eq!(w.view_shown("hello"), Some((json!({ "n": 3 }), 1)));
        assert_eq!(w.view_shown("hello_two"), None);
        // The same view again: the same revision; another: the next.
        w.put_addon("hello", &json!({ "value": "4", "view": { "n": 3 } }), "数数", None, true, 0).unwrap();
        assert_eq!(w.view_shown("hello").map(|v| v.1), Some(1));
        w.put_addon("hello", &json!({ "value": "5", "view": { "n": 5 } }), "数数", None, true, 0).unwrap();
        assert_eq!(w.view_shown("hello"), Some((json!({ "n": 5 }), 2)));
        // A plugin with no view.html: kept, never drawn by a view.
        w.put_addon("other", &json!({ "value": "1", "view": { "n": 1 } }), "x", None, false, 0).unwrap();
        assert_eq!((w.view_of("other"), w.view_shown("other")), (Some(json!({ "n": 1 })), None));
        assert!(w.remove_addons(|id| id == "other"));
        assert!(!w.expire(u64::MAX));
        // A script cannot take its id; nor can it take a built-in one's or a big view.
        assert!(w.put(&json!({ "id": "hello", "label": "fake" }), 0).is_err());
        assert!(w.put_addon("monitor", &json!({}), "x", None, true, 0).is_err());
        assert!(w.put_addon("hello", &json!({ "view": "x".repeat(VIEW) }), "x", None, true, 0).is_err());
        assert_eq!(w.addons_of(|id| id.starts_with("hello")), 2);
        assert!(w.may_nudge("addon:hello", 0) && !w.may_nudge("addon:hello", 59_000) && w.may_nudge("addon:hello", 60_000));
        assert!(w.remove_addons(|id| id == "hello_two"));
        assert!(w.remove_addons(|id| id.starts_with("hello")));
        assert!(scripted(w.view(0, &[], &[], &|_| None)).as_array().unwrap().is_empty());
    }

    // A script widget is turned away only for a plugin's widget up now, not
    // for any id that begins like a plugin's: a `cpu` plugin with no
    // `cpu_temp` widget does not block the person's `cpu_temp` (finding 11).
    #[test]
    fn a_plugin_claims_only_its_own_widgets() {
        let mut w = Widgets::default();
        assert!(!w.is_addon("cpu_temp"), "nothing yet");
        // The person's script widget cpu_temp goes in: no plugin made it.
        assert!(w.put(&json!({ "id": "cpu_temp", "label": "CPU 温度", "value": "61°" }), 0).is_ok());
        // A cpu plugin with its own widget (cpu, cpu_load): those are claimed.
        w.put_addon("cpu", &json!({ "value": "20%" }), "CPU", None, false, 0).unwrap();
        w.put_addon("cpu_load", &json!({ "value": "1.2" }), "CPU", None, false, 0).unwrap();
        assert!(w.is_addon("cpu") && w.is_addon("cpu_load"));
        assert!(!w.is_addon("cpu_temp"), "the person’s, not the plugin’s");
        assert_eq!(w.addon_ids(|id| id == "cpu" || id.starts_with("cpu_")).len(), 2, "its two, not cpu_temp");
    }

    #[test]
    fn bad_widgets_say_why() {
        let mut w = Widgets::default();
        assert!(w.put(&json!({ "id": "Has Space", "label": "x" }), 0).is_err());
        assert!(w.put(&json!({ "id": "x" }), 0).is_err());
        assert!(w.put(&json!({ "id": "monitor", "label": "mine" }), 0).is_err());
        for n in 0..MAX_SCRIPTED {
            w.put(&json!({ "id": format!("w{n}"), "label": "x" }), 0).unwrap();
        }
        assert!(w.put(&json!({ "id": "one-more", "label": "x" }), 0).is_err());
    }

    #[test]
    fn widgets_go_when_their_script_stops_and_nudge_once_a_minute() {
        let mut w = Widgets::default();
        let put = w.put(&json!({ "id": "cal", "label": "15:00 设计评审", "ttl": 10, "nudge": "5 分钟后开会" }), 0).unwrap();
        assert_eq!(put.nudge.as_deref(), Some("5 分钟后开会"));
        assert!(w.put(&json!({ "id": "cal", "label": "15:00 设计评审", "ttl": 10, "nudge": true }), 30_000).unwrap().nudge.is_none());
        assert_eq!(w.put(&json!({ "id": "cal", "label": "15:00 设计评审", "ttl": 10, "nudge": true }), 61_000).unwrap().nudge.as_deref(), Some(""));
        assert!(!w.expire(70_000));
        assert!(w.expire(71_001));
    }

    #[test]
    fn built_ins_stay_first_and_the_order_is_the_persons() {
        let mut w = Widgets::default();
        w.put(&json!({ "id": "a", "label": "A" }), 0).unwrap();
        assert!(w.set_built_in("monitor", json!("1"), 0));
        assert!(!w.set_built_in("monitor", json!("1"), 5));
        let ids = |v: Value| v.as_array().unwrap().iter().map(|w| w["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        // The ones not measured are listed too, without a value.
        let none = |_: &str| None;
        let all = w.view(0, &[], &[], &none);
        assert_eq!(ids(all.clone()), ["monitor", "today", "tokens", "a"]);
        assert_eq!((all[0]["value"].clone(), all[1]["value"].clone(), all[1]["icon"].clone()), (json!("1"), Value::Null, json!("today")));
        assert_eq!(ids(w.view(0, &[], &["a".into()], &none))[0], "a");
        assert_eq!(w.view(0, &["tokens".into()], &[], &none)[2]["on"], false);
        // A plugin's widgets go where the plugin was put, and say whose they are.
        let mine = |id: &str| (id == "a").then(|| "mine".to_string());
        let view = w.view(0, &[], &["mine".into()], &mine);
        assert_eq!((view[0]["id"].clone(), view[0]["plugin"].clone()), (json!("a"), json!("mine")));
        assert!(w.remove_scripted(|id| id == "a") && !w.remove_scripted(|id| id == "sys"));
        // A mail account's: hers, kept, not a script's to take over.
        assert!(w.put_owned("inbox-1", "mail", "", json!("王总：周五的方案"), json!("3"), Value::Null, true, 0));
        assert!(!w.put_owned("inbox-1", "mail", "", json!("王总：周五的方案"), json!("3"), Value::Null, true, 9));
        assert!(w.put(&json!({ "id": "inbox-1", "label": "mine" }), 0).is_err());
        assert_eq!(w.view(0, &[], &[], &none)[3]["from"], "mail");
        assert!(!w.expire(u64::MAX) && w.remove("inbox-1"));
        w.put(&json!({ "id": "a", "label": "A" }), 0).unwrap();
        // Built-in ones never go; a script's does.
        assert!(w.expire(u64::MAX));
        assert_eq!(ids(w.view(0, &[], &[], &none)), ["monitor", "today", "tokens"]);
    }

    #[test]
    fn private_widgets_say_so_and_rates_read_short() {
        let mut w = Widgets::default();
        w.put(&json!({ "id": "mail", "label": "王总：周五的方案", "value": "3 封未读", "private": true }), 0).unwrap();
        assert_eq!(scripted(w.view(0, &[], &[], &|_| None))[0]["private"], true);
        assert_eq!(w.label_of("mail").map(|l| l.2), Some(true));
        assert_eq!([rate(80.0), rate(8_400.0), rate(81_234.0), rate(1_234_567.0), rate(250_000_000.0)], ["80B", "8.4K", "81K", "1.2M", "250M"]);
    }

    #[test]
    fn today_counts_and_starts_again_each_day() {
        let dir = std::env::temp_dir().join(format!("wakuwaku-today-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = Today::load(&dir, "2026-10-09");
        t.turns = 12;
        t.worked_ms = 103 * 60_000;
        t.approvals = 5;
        t.save(&dir);
        assert_eq!(Today::load(&dir, "2026-10-09"), t);
        assert_eq!(t.words(), json!({ "key": "widget.todayValue", "vars": { "turns": "12", "time": "1:43", "approvals": "5" } }));
        assert_eq!(Today::load(&dir, "2026-10-10").turns, 0);
        assert!(t.roll("2026-10-10") && t.turns == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn today_under_a_minute_in_seconds_and_antigravity_s_approvals_never_counted() {
        let words = |turns, agy_turns, worked_ms, approvals| Today { date: String::new(), turns, agy_turns, worked_ms, approvals, hours: [0; 24] }.words();
        let seconds = |n: &str| json!({ "key": "widget.todaySeconds", "vars": { "n": n } });
        assert_eq!(words(3, 0, 45_600, 1)["vars"]["time"], seconds("45"));
        assert_eq!(words(1, 0, 400, 0)["vars"]["time"], seconds("1"));
        assert_eq!((words(0, 0, 0, 0)["vars"]["time"].clone(), words(9, 0, 60_000, 0)["vars"]["time"].clone()), (json!("0:00"), json!("0:01")));
        // Antigravity's turns alone: no approvals to count, "—".
        assert_eq!(words(2, 2, 45_000, 0)["key"], "widget.todayValueAgy");
        assert_eq!(words(3, 2, 45_000, 0)["key"], "widget.todayValue");
        assert_eq!(words(0, 0, 0, 0)["key"], "widget.todayValue");
        let dir = std::env::temp_dir().join(format!("wakuwaku-today-agy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = Today { date: "2026-10-14".into(), turns: 4, agy_turns: 3, worked_ms: 1, approvals: 0, hours: [0; 24] };
        t.save(&dir);
        assert_eq!(Today::load(&dir, "2026-10-14"), t);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A detail as the spec has it: the sizes in their order, a series, rows,
    // a few words more; anything else dropped, long words cut with "…", so a
    // script cannot swell the island.
    // A plugin's buttons are kept, checked: those that will do, four at
    // most, off kept; a script's are dropped, its detail otherwise as it
    // was (and a detail of nothing but dropped buttons is none).
    #[test]
    fn buttons_are_a_plugins_alone() {
        let sent = json!({ "id": "media", "label": "Yellow", "detail": { "extra": "1:02 / 4:29", "actions": [{ "id": "prev", "icon": "prev", "off": true }, { "id": "toggle", "icon": "pause" }, { "id": "next", "icon": "next", "off": false }, { "id": "Bad", "icon": "next" }, { "id": "noicon" }, { "id": "x", "icon": "heart" }, { "id": "a", "icon": "play" }, { "id": "b", "icon": "play" }, { "id": "c", "icon": "play" }] } });
        let mut w = Widgets::default();
        assert!(w.put_from(&sent, 0, true).is_ok());
        let detail = w.view(0, &[], &[], &|_| None).as_array().unwrap().iter().find(|x| x["id"] == "media").unwrap()["detail"].clone();
        assert_eq!(detail["extra"], "1:02 / 4:29");
        assert_eq!(detail["actions"], json!([{ "id": "prev", "icon": "prev", "off": true }, { "id": "toggle", "icon": "pause" }, { "id": "next", "icon": "next" }, { "id": "a", "icon": "play" }]));
        let mut w = Widgets::default();
        assert!(w.put(&json!({ "id": "mine", "label": "x", "detail": { "actions": [{ "id": "play", "icon": "play" }] } }), 0).is_ok());
        let all = w.view(0, &[], &[], &|_| None);
        let mine = all.as_array().unwrap().iter().find(|x| x["id"] == "mine").unwrap();
        assert_eq!(mine["detail"], Value::Null, "a script's buttons dropped, nothing else of a detail: none");
        assert_eq!(actions_of(Some(&json!("play"))), Value::Null);
        assert_eq!(actions_of(Some(&json!([{ "id": "play", "icon": "play", "label": "Play" }]))), json!([{ "id": "play", "icon": "play" }]), "nothing but id, icon and off");
    }

    #[test]
    fn a_detail_is_checked_and_cut() {
        assert_eq!(detail_of(None), Value::Null);
        assert_eq!(detail_of(Some(&json!("  "))), Value::Null);
        assert_eq!(detail_of(Some(&json!(42))), Value::Null);
        assert_eq!(detail_of(Some(&json!({}))), Value::Null);
        assert_eq!(detail_of(Some(&json!(" 阴 · Dresden "))), json!({ "extra": "阴 · Dresden" }));
        let d = detail_of(Some(&json!({
            "sizes": ["l", "x", "s", "s"],
            "series": { "points": (0..150).map(f64::from).collect::<Vec<_>>(), "unit": "一二三四五六七八九十一二三四五六七", "hi": 100, "lo": "low" },
            "rows": [
                { "from": "Werner Haselmayr-Schneider", "subject": "x".repeat(70), "at": 1_791_890_400_250u64, "secret": "no" },
                { "code": "AAPL", "price": 230.4, "change": "+0.8%", "points": [1, "two", 3] },
                { "nothing": true },
                "not a row",
            ],
            "extra": "最高 16° 最低 8°",
            "colour": "#fff",
        })));
        assert_eq!(d["sizes"], json!(["s", "l"]));
        let points = d["series"]["points"].as_array().unwrap();
        // The last POINTS kept.
        assert_eq!((points.len(), points[0].as_f64(), points[119].as_f64()), (120, Some(30.0), Some(149.0)));
        assert_eq!((d["series"]["unit"].as_str().unwrap().chars().count(), d["series"]["hi"].as_f64(), d["series"].get("lo")), (16, Some(100.0), None));
        let rows = d["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{d}");
        assert_eq!(rows[0]["from"], "Werner Haselmay…");
        assert_eq!((rows[0]["subject"].as_str().unwrap().chars().count(), rows[0]["at"].as_u64(), rows[0].get("secret")), (60, Some(1_791_890_400_250), None));
        // A number for words is taken as words; the points numbers alone.
        assert_eq!((rows[1]["price"].as_str(), rows[1]["points"].clone()), (Some("230.4"), json!([1.0, 3.0])));
        assert_eq!(d["extra"], "最高 16° 最低 8°");
        assert!(d.get("colour").is_none());
        // Twelve rows at most.
        let many: Vec<_> = (0..20).map(|i| json!({ "name": format!("r{i}") })).collect();
        assert_eq!(detail_of(Some(&json!({ "rows": many })))["rows"].as_array().unwrap().len(), 12);
        // A series with no number in it is none.
        assert_eq!(detail_of(Some(&json!({ "series": { "points": ["a", null] } }))), Value::Null);
        // Sent with a widget, kept with it; another without, gone.
        let mut w = Widgets::default();
        w.put(&json!({ "id": "weather", "label": "Dresden · 阴", "value": "11°", "detail": { "sizes": ["s", "m", "l"], "extra": "8°~16°" } }), 0).unwrap();
        assert_eq!(scripted(w.view(0, &[], &[], &|_| None))[0]["detail"], json!({ "sizes": ["s", "m", "l"], "extra": "8°~16°" }));
        w.put(&json!({ "id": "weather", "label": "Dresden · 阴", "value": "11°" }), 1).unwrap();
        assert_eq!(scripted(w.view(1, &[], &[], &|_| None))[0]["detail"], Value::Null);
    }

    // A built-in widget's detail changes it as its words do; one set without
    // a detail keeps the one it had. A mail account's, the same.
    #[test]
    fn a_built_in_detail_is_kept_with_its_words() {
        let mut w = Widgets::default();
        assert!(w.set_built_in_with("today", json!("1"), json!({ "sizes": ["s"] }), 0));
        assert!(!w.set_built_in_with("today", json!("1"), json!({ "sizes": ["s"] }), 1));
        assert!(w.set_built_in_with("today", json!("1"), json!({ "sizes": ["s", "m"] }), 2));
        assert!(w.set_built_in("today", json!("2"), 3));
        let today = w.view(3, &[], &[], &|_| None).as_array().unwrap().iter().find(|x| x["id"] == "today").cloned().unwrap();
        assert_eq!(today["detail"], json!({ "sizes": ["s", "m"] }));
        let rows = json!({ "rows": [{ "from": "Anna", "subject": "周五见" }] });
        assert!(w.put_owned("inbox-1", "mail", "", json!("Anna：周五见"), json!("1"), rows.clone(), true, 0));
        assert!(!w.put_owned("inbox-1", "mail", "", json!("Anna：周五见"), json!("1"), rows, true, 1));
        assert!(w.put_owned("inbox-1", "mail", "", json!("Anna：周五见"), json!("1"), json!({ "rows": [] }), true, 2));
    }

    // Today's turns by the hour: counted in the hour begun, kept with the
    // day, gone with it; its detail the bars.
    #[test]
    fn today_counts_its_turns_by_the_hour() {
        let dir = std::env::temp_dir().join(format!("wakuwaku-today-hours-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = Today::load(&dir, "2026-10-16");
        let hour = 13;
        t.begun(2, hour);
        t.begun(1, hour);
        assert_eq!((t.turns, t.hours[hour], t.hours.iter().sum::<u64>()), (3, 3, 3));
        t.save(&dir);
        assert_eq!(Today::load(&dir, "2026-10-16").hours, t.hours);
        assert_eq!(Today::load(&dir, "2026-10-17").hours, [0; 24]);
        let d = t.detail();
        assert_eq!((d["sizes"].clone(), d["series"]["points"].as_array().unwrap().len()), (json!(["s", "m", "l"]), 24));
        assert_eq!(d["series"]["points"][hour], 3);
        assert!(t.roll("2026-10-17") && t.hours == [0; 24]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
