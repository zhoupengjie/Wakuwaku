use super::*;
use crate::preferences::{prepare, Refresh};
use serde_json::json;
use waku_foundation::lock::none_held;
use waku_settings::config;

fn services(dir: &std::path::Path) -> Services {
    let hub = agent_hub::Hub::with_token("test".into(), "test.token".into(), 0);
    Services::new(Runtime::new(config::defaults(), hub), Today::load(dir, "2026-01-01"))
}

#[test]
fn a_page_has_only_the_settings_she_offered_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = config::Config::from_map(config::defaults());
    let value = json!({
        "scale": 0.55, "display": "island", "out": true,
        "lang": "en", "dnd": true, "port": 1, "arbitrary": true,
        "monitor": { "every": 0 }, "plugins": { "no-such-plugin": { "on": true } }
    });
    let update = prepare(dir.path(), &config, &value, |_| panic!("no valid password setting"));
    assert_eq!((update.scale, update.display.as_deref(), update.out), (Some(0.55), Some("island"), Some(true)));
    assert_eq!(json!(update.rest), json!({ "lang": "en", "dnd": true }));
    assert!(update.dismiss);
    assert!(!update.sync_plugins);
    let refresh = Refresh::for_patch(&update.rest);
    assert!(refresh.visibility && refresh.shortcuts);
    assert!(!refresh.monitor && !refresh.top && !refresh.stow);
}

#[test]
fn a_rejected_shortcut_does_not_discard_her_other_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = config::Config::from_map(config::defaults());
    let value = json!({ "shortcutDeny": "Alt+Y", "scale": -1, "islandHideUnder": true });
    let update = prepare(dir.path(), &config, &value, |v| v);
    assert_eq!(update.scale, None);
    assert_eq!(json!(update.rest), json!({ "islandHideUnder": true }));
    let refresh = Refresh::for_patch(&update.rest);
    assert!(refresh.stow && !refresh.shortcuts);
}

#[test]
fn a_script_cannot_erase_a_plugins_widget_or_claim_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let services = services(dir.path());
    services.widgets.lock().unwrap().put_addon("hello", &json!({ "value": "mine" }), "Hello", None, false, 0).unwrap();
    for input in [json!({ "id": "hello", "label": "new" }), json!({ "id": "hello", "remove": true })] {
        assert_eq!(services.put_widget(&input, false, 1000).err(), Some("id: taken by a plugin"));
    }
    let other = json!({ "id": "hello_mine", "label": "Other", "value": "1", "nudge": "look" });
    let put = services.put_widget(&other, false, 1000).unwrap();
    none_held("after publishing the widget");
    assert_eq!(put.nudge.as_deref(), Some("look"));
    assert!(services.nudge(&put.id, "look", serde_json::Value::Null).is_some());
    assert!(services.widgets.lock().unwrap().is_addon("hello"));
    assert!(services.widgets_said(1001).as_array().unwrap().iter().any(|v| v["id"] == "hello_mine"));
}

#[test]
fn nobody_is_nudged_for_an_off_widget() {
    let dir = tempfile::tempdir().unwrap();
    let s = services(dir.path());
    let widget = json!({ "id": "tide", "label": "Tide", "value": "high" });
    s.put_widget(&widget, false, 0).unwrap();
    assert!(s.is_in_island("tide"));
    s.runtime.keep_settings(dir.path(), |m| { m.insert("widgetsOff".into(), json!(["tide"])); });
    assert!(!s.is_in_island("tide"));
    assert!(!s.is_widget_wanted("tide"));
    assert!(s.nudge("tide", "look", serde_json::Value::Null).is_none());
}

#[test]
fn starting_twice_keeps_the_hub_token_in_her_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Services::open(dir.path(), config::defaults(), "2026-01-01");
    let (_, failed) = open();
    assert!(failed.is_none());
    let token = dir.path().join("agent-hub/token");
    let first = std::fs::read(&token).unwrap();
    assert!(!first.is_empty());
    assert!(open().1.is_none());
    assert_eq!(std::fs::read(token).unwrap(), first);
}

#[test]
fn she_can_start_when_the_hub_folder_is_unwritable() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("agent-hub");
    std::fs::write(&file, b"occupied").unwrap();
    let (services, failed) = Services::open(dir.path(), config::defaults(), "2026-01-01");
    assert!(failed.is_some());
    assert_eq!(std::fs::read(file).unwrap(), b"occupied");
    assert_eq!(services.runtime.config().lang, config::Config::from_map(config::defaults()).lang);
}
