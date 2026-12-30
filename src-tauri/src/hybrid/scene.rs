//! Project the current service snapshot into the two surfaces. Native helpers
//! receive only display data and opaque, revocable references to shell items.
use crate::{now_ms, taskbar, Shared};
use serde_json::Value;
use std::time::Instant;
use waku_desktop::hybrid::{Prompt, Session, State, Task};
use waku_monitor::monitor::Net;
use waku_platform::calendar;
use waku_widgets::rate;

fn field<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or_default()
}

fn text(value: &str, max: usize) -> String {
    let mut it = value.chars();
    let mut result: String = it
        .by_ref()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if it.next().is_some() {
        result.push('…');
    }
    result
}

// Her agents use the same nested translation keys as the pages. Only read
// a bounded, display-only vocabulary. Never parse an inserted value again.
fn detail(lang: &str, value: &Value, depth: usize) -> String {
    if depth > 3 {
        return String::new();
    }
    if let Some(raw) = value.as_str() {
        return text(raw, 160);
    }
    let key = field(value, "key");
    if !key.starts_with("detail.") && !key.starts_with("step.") {
        return String::new();
    }
    let template = crate::i18n::t(lang, key);
    if template == key {
        return String::new();
    }
    let mut rest = template.as_str();
    let mut result = String::new();
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, tail)) = after.split_once('}') else {
            return String::new();
        };
        let argument = detail(lang, &value["vars"][name], depth + 1);
        if argument.trim().is_empty() {
            return String::new();
        }
        result.push_str(before);
        result.push_str(&argument);
        rest = tail;
    }
    result.push_str(rest);
    text(&result, 160)
}

fn session_detail(lang: &str, v: &Value) -> String {
    let rendered = detail(lang, &v["detail"], 0);
    if rendered.is_empty() && field(v, "mood") == "waiting" {
        crate::i18n::t(lang, "detail.needsYou")
    } else {
        rendered
    }
}

pub(super) fn prompt(value: &Value) -> Option<Prompt> {
    let id = value["id"].as_u64()?;
    let kind = field(value, "kind");
    let app = kind == "app";
    let (source, title, detail) = if app {
        (
            field(value, "app"),
            field(value, "title"),
            field(value, "text"),
        )
    } else {
        let source = match field(value, "from") {
            "" => "Claude Code",
            from => from,
        };
        let detail = match kind {
            "question" if field(value, "title").trim().is_empty() => {
                field(&value["questions"][0], "question")
            }
            "question" => field(value, "title"),
            _ => field(value, "summary"),
        };
        (source, field(value, "tool"), detail)
    };
    // The existing permission view summarizes files, plans, resources and
    // choices. An excerpt must never be used to approve the whole request.
    let command = kind == "permission"
        && matches!(title, "Bash" | "PowerShell")
        && source != "opencode"
        // A sandbox exception or wider access described outside the summary
        // must be reviewed in the original program.
        && value["reason"].is_null()
        && !detail.trim().is_empty();
    let complete = !title.is_empty() && source.chars().count() <= 40 && title.chars().count() <= 64
        && detail.chars().count() <= 360 && !detail.ends_with('…')
        && ![source, title, detail].iter().any(|v| v.chars().any(|c| c.is_control()
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}')));
    Some(Prompt {
        id,
        app,
        source: text(source, 40),
        title: text(title, 64),
        detail: text(detail, 360),
        actionable: complete && (app || command),
    })
}

pub(super) fn snapshot(sh: &Shared) -> State {
    let (year, month, day, ms) = calendar::local_now();
    let mins = ms / 60_000;
    let visible = sh.is_visible();
    let lang = sh.lang();
    let mut scene = State {
        zh: lang == "zh",
        clock: format!("{:02}:{:02}", mins / 60, mins % 60),
        date: format!("{year:04}-{month:02}-{day:02}"),
        mood: "idle".into(),
        ..Default::default()
    };
    if visible {
        let snapshot = sh.services.runtime.sessions.snapshot(now_ms());
        scene.mood = field(&snapshot.now, "mood").to_string();
        scene.sessions = snapshot
            .sessions
            .as_array()
            .into_iter()
            .flatten()
            .take(128)
            .map(|v| {
                let id = field(v, "id");
                let can_jump =
                    v["jump"].as_bool() == Some(true) && !id.is_empty() && id.len() <= 1024;
                Session {
                    id: if id.len() <= 1024 {
                        id.into()
                    } else {
                        String::new()
                    },
                    project: text(field(v, "project"), 80),
                    name: text(field(v, "name"), 128),
                    agent: text(field(v, "agent"), 32),
                    mood: text(field(v, "mood"), 32),
                    detail: session_detail(lang, v),
                    jump: can_jump,
                }
            })
            .collect();
        scene.prompts = sh
            .services
            .runtime
            .prompts
            .views()
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(prompt)
            .take(32)
            .collect();
        if !scene.prompts.is_empty() {
            scene.mood = "waiting".into();
        }
    }
    scene
}

pub(super) fn ordered_buttons(all: &Value, order: &[String]) -> Value {
    let mut buttons = Vec::new();
    for mut group in waku_desktop::winkeys::ordered(all, order) {
        let windows = group["windows"].take();
        let list = windows.as_array().map_or(&[][..], |a| a.as_slice());
        if list.is_empty() && group["pinned"] == true {
            group["windows"] = Value::Array(Vec::new());
            buttons.push(group);
        } else {
            for window in list.iter().filter(|w| w["id"].is_i64()) {
                let mut item = group.clone();
                item["windows"] = Value::Array(vec![window.clone()]);
                buttons.push(item);
                if buttons.len() == 64 {
                    break;
                }
            }
        }
        if buttons.len() == 64 {
            break;
        }
    }
    Value::Array(buttons)
}

#[derive(Clone, PartialEq)]
enum Target {
    Window(i64),
    Pinned(String, Option<String>),
    Tray(u64),
}

pub(super) enum TrayPress {
    Left,
    Right,
    Double,
}

#[derive(Default)]
pub(super) struct Shell {
    next: u64,
    items: Vec<(Target, Task)>,
    pub dark: bool,
}

impl Shell {
    fn icon(v: &Value, remaining: &mut usize) -> String {
        let encoded = field(v, "png");
        let data = encoded
            .strip_prefix("data:image/png;base64,")
            .unwrap_or(encoded);
        if data.len() > (*remaining).min(96 * 1024) {
            return String::new();
        }
        *remaining -= data.len();
        data.to_string()
    }

    pub fn update(&mut self, windows: &Value, tray: &Value) {
        let old = std::mem::take(&mut self.items);
        let mut remaining: usize = 2 * 1024 * 1024;
        let mut add = |target, title: &str, active: bool, icon: &Value| {
            if self.items.iter().any(|(t, _)| *t == target) {
                return;
            }
            let previous = old.iter().find(|(t, _)| *t == target).map(|(_, task)| task);
            let key = previous.map(|task| task.key).unwrap_or_else(|| {
                self.next += 1;
                self.next
            });
            let running = !matches!(target, Target::Pinned(..));
            let reachable = !matches!(target, Target::Tray(_)) || icon["reach"] != false;
            self.items.push((
                target,
                Task {
                    key,
                    title: text(title, 96),
                    active,
                    running,
                    reachable,
                    icon: Self::icon(icon, &mut remaining),
                },
            ));
        };
        for group in windows.as_array().into_iter().flatten().take(64) {
            let list = group["windows"].as_array().map_or(&[][..], |v| &v[..]);
            if list.is_empty() && group["pinned"] == true {
                let path = field(group, "path").to_string();
                let app = group["id"].as_str().map(str::to_string);
                add(
                    Target::Pinned(path, app),
                    field(group, "name"),
                    false,
                    group,
                );
            }
            for window in list.iter().take(12) {
                if let Some(id) = window["id"].as_i64() {
                    let icon = if field(group, "png").is_empty() {
                        window
                    } else {
                        group
                    };
                    add(
                        Target::Window(id),
                        field(window, "title"),
                        window["front"] == true,
                        icon,
                    );
                }
            }
        }
        for item in tray.as_array().into_iter().flatten().take(128) {
            if let Some(key) = item["key"].as_u64() {
                let tip = field(item, "tip");
                add(
                    Target::Tray(key),
                    if tip.is_empty() {
                        field(item, "name")
                    } else {
                        tip
                    },
                    false,
                    item,
                );
            }
        }
        if let Some(mode) = taskbar::look_value()["mode"].as_str() {
            self.dark = mode != "light";
        }
    }

    pub fn populate(&self, state: &mut State) {
        for (target, task) in &self.items {
            if matches!(target, Target::Tray(_)) {
                state.tray.push(task.clone());
            } else {
                state.tasks.push(task.clone());
            }
        }
    }

    pub fn press(&self, sh: &Shared, key: u64, tray: Option<TrayPress>, hwnd: isize) {
        let Some((target, _)) = self
            .items
            .iter()
            .find(|(_, task)| task.reachable && task.key == key)
        else {
            return;
        };
        match (target, tray) {
            (Target::Window(id), None) => {
                taskbar::taskbar_window(*id, "press".into());
            }
            (Target::Pinned(path, id), None) => {
                waku_taskbar::win::app(sh, "launch", path, id.as_deref());
            }
            (Target::Tray(k), Some(press)) => {
                let clicks: &[&str] = match press {
                    TrayPress::Left => &["leftDown", "leftUp"],
                    TrayPress::Right => &["rightDown", "rightUp"],
                    TrayPress::Double => &["double"],
                };
                for press in clicks {
                    waku_taskbar::win::press(sh, *k, press, hwnd);
                }
            }
            _ => (),
        }
    }
}

#[derive(Default)]
pub(super) struct Traffic {
    reader: Option<Net>,
    last: Option<(u64, u64, Instant)>,
    pub down: String,
    pub up: String,
}

impl Traffic {
    pub fn read(&mut self, now: Instant) {
        let Some((d, u, reset)) = self.reader.get_or_insert_with(Net::new).read() else {
            self.suspend();
            return;
        };
        if let Some((prev_d, prev_u, at)) = self.last.filter(|_| !reset) {
            let seconds = now.saturating_duration_since(at).as_secs_f64().max(0.5);
            let value = |a: u64, b: u64| {
                format!(
                    "{}/s",
                    rate((a as u32).wrapping_sub(b as u32) as f64 / seconds)
                )
            };
            self.down = value(d, prev_d);
            self.up = value(u, prev_u);
        } else {
            self.down.clear();
            self.up.clear();
        }
        self.last = Some((d, u, now));
    }

    pub fn suspend(&mut self) {
        self.last = None;
        self.up.clear();
        self.down.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keyboard_slots_match_individual_windows_and_user_order() {
        let groups = json!([
            {"app":"a","windows":[{"id":1},{"id":2}]},
            {"app":"ignored","windows":[]},
            {"app":"b","pinned":true,"windows":[]},
            {"app":"c","windows":[{"id":3}]}
        ]);
        let slots = ordered_buttons(&groups, &["b".into(), "c".into()]);
        assert_eq!(slots.as_array().unwrap().len(), 4);
        assert_eq!(slots[0]["app"], "b");
        for (i, id) in [3, 1, 2].into_iter().enumerate() {
            assert_eq!(slots[i + 1]["windows"][0]["id"], id);
        }
    }

    #[test]
    fn nested_approval_uses_the_session_language_and_preserves_literal_input() {
        let v = json!({"mood":"waiting","detail":{"key":"detail.approveIn",
            "vars":{"app":"Sandbox","what":{"key":"step.write","vars":{"file":"{app}.rs"}}}}});
        let chinese = session_detail("zh", &v);
        let english = session_detail("en", &v);
        assert!(chinese.contains("Sandbox") && chinese.contains("写 {app}.rs"));
        assert!(english.contains("Sandbox") && english.contains("{app}.rs"));
        assert_ne!(chinese, english);
        let unknown = json!({"mood":"waiting","detail":{"key":"unknown"}});
        assert_eq!(session_detail("zh", &unknown), "需要你看一下");
    }

    #[test]
    fn questions_have_a_preview_but_no_binary_answer() {
        let v = json!({"id": 5, "kind":"question", "tool":"AskUserQuestion",
            "title":"", "questions":[{"question":"Which view?"}]});
        let p = prompt(&v).unwrap();
        assert!(!p.actionable);
        assert_eq!(p.detail, "Which view?");
    }

    #[test]
    fn a_summary_cannot_grant_permission_to_a_larger_operation() {
        let mut v = json!({"id":17,"kind":"permission","tool":"Bash","summary":"cargo check"});
        assert!(prompt(&v).unwrap().actionable);
        v["reason"] = json!("extra access");
        assert!(!prompt(&v).unwrap().actionable);
        v["reason"] = Value::Null;
        for bad in ["echo a…", "echo a\necho b", "echo a\u{202e}", ""] {
            v["summary"] = json!(bad);
            assert!(!prompt(&v).unwrap().actionable);
        }
        v["summary"] = json!("Cargo.toml");
        v["tool"] = json!("Write");
        assert!(!prompt(&v).unwrap().actionable);
        let app =
            json!({"id":18,"kind":"app","app":"Calendar","title":"Confirm","text":"a".repeat(400)});
        assert!(!prompt(&app).unwrap().actionable);
    }
}
