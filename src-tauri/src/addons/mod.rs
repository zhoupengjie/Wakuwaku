// The desktop checks callers and owns WebView navigation and events.
// Her installed plugins and all their grants stay in waku-addons.
use std::path::Path;
use std::sync::Arc;
#[cfg(windows)]
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
pub use waku_addons::{broken_view, clean_conf, is_conf_ok, is_known, owner_of, start, sync, view, views_paused, views_running, Kind, SCHEME};
use waku_addons::{call, manage, may_view, respond_with_sdk, running, view_call, view_file, Event, Host};

#[cfg(windows)]
use waku_addons::{is_frame_page, is_letter_page};

use crate::lock::Lock;
use crate::{shared, Shared};

mod files;
mod page;
pub use files::*;
pub use page::*;

impl Host for Shared {
    fn config(&self) -> Arc<crate::config::Config> { Shared::config(self) }
    fn change(&self, patch: Value) { shared(&self.app).change(patch); }
    fn clean_plugins(&self, settings: &Value) -> Value { crate::plugins::clean(settings) }
    fn sync_plugins(&self) -> bool { crate::plugins::sync(self) }
    fn push_settings(&self) { Shared::push_settings(self) }
    fn snapshot(&self) -> Value { crate::settings::snapshot(self) }
    fn widgets(&self) -> &Lock<crate::widgets::Widgets> { &self.widgets }
    fn widgets_view(&self) -> Value { Shared::widgets_view(self) }
    fn redraw_widgets(&self) { Shared::redraw_widgets(self) }
    fn nudge_widget(&self, id: &str, text: &str) { Shared::nudge_widget(self, id, text) }
    fn hardware(&self) -> Value { waku_monitor::monitor::reading_now() }
    fn pick_zip(&self) -> Option<String> {
        let lang = self.lang();
        crate::paper::pick_file(&crate::i18n::t(lang, "addons.pickZip"), &crate::i18n::t(lang, "addons.zips"), "*.zip", crate::island::hwnd(self))
    }
    fn gitee_first(&self) -> bool { crate::updates::gitee_first(self) }
    fn views_changed(&self) { crate::desk::views(self); }
    fn send(&self, event: Event<'_>) {
        let _ = match event {
            Event::Changed(list) => self.app.emit_to("island", "addons:changed", list),
            Event::View(msg) => self.app.emit_to("island", "addons:view", msg),
            Event::Progress(step) => self.app.emit_to("island", "market:progress", step),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, path::PathBuf};
    use waku_addons::*;
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wakuwaku-addons-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_plugin_leaves_no_place_behind() {
        let settings = json!({
            "plugins": { "hello": { "on": true }, "weather": { "on": true } },
            "taskbarLayout": { "left": ["her"], "right": [
                { "id": "wa", "type": "plugin", "of": "hello", "size": "M" },
                { "id": "wb", "type": "stack", "items": [{ "type": "plugin", "of": "hello" }, { "type": "widget", "of": "today", "icon": "today" }] },
                { "id": "wc", "type": "carousel", "items": [{ "type": "widget", "of": "hello_x" }, { "type": "plugin", "of": "weather" }, { "type": "widget", "of": "tokens" }] },
                "clock"
            ] },
            "deskLayout": [
                { "id": "wd", "type": "widget", "of": "hello", "size": "s" },
                { "id": "we", "type": "stack", "size": "m", "d": "d1", "items": [{ "type": "plugin", "of": "hello" }, { "type": "widget", "of": "monitor" }] },
                { "id": "wf", "type": "board", "items": [{ "type": "plugin", "of": "hello", "size": "s", "at": [0, 0] }, { "type": "widget", "of": "today", "size": "s", "at": [2, 0] }] },
                { "id": "wg", "type": "widget", "of": "hellox", "size": "s" }
            ],
            "capsule": { "members": [{ "key": "plugin:hello", "mode": "turn" }, { "key": "widget:hello_x", "mode": "pin" }, { "key": "widget:today", "mode": "turn" }], "spin": 8 },
            "widgetsOff": ["hello_x", "tokens"],
            "widgetOrder": ["hello", "today"],
            "widgetSize": { "hello": "M", "today": "S" },
            "boardSets": [
                { "id": "s1", "name": "a", "items": [{ "type": "plugin", "of": "hello", "size": "s", "at": [0, 0] }], "saved": 1 },
                { "id": "s2", "name": "b", "items": [{ "type": "plugin", "of": "hello", "size": "s", "at": [0, 0] }, { "type": "widget", "of": "today", "size": "s", "at": [2, 0] }], "saved": 1 }
            ],
            "lang": "zh"
        });
        // The widgets this plugin actually made: its own, and the sub `hello_x`.
        // A person's `hellox` / `hellox` widget is not among them, so it stays.
        let widgets = HashSet::from(["hello".to_string(), "hello_x".to_string()]);
        let patch = without_plugin(settings.as_object().unwrap(), "hello", &widgets);
        assert_eq!(patch["plugins"], json!({ "weather": { "on": true } }));
        assert_eq!(
            patch["taskbarLayout"]["right"],
            json!([
                { "id": "wb", "type": "widget", "of": "today", "size": "M", "icon": "today" },
                { "id": "wc", "type": "carousel", "items": [{ "type": "plugin", "of": "weather" }, { "type": "widget", "of": "tokens" }] },
                "clock"
            ])
        );
        assert_eq!(patch["taskbarLayout"]["left"], json!(["her"]));
        assert_eq!(
            patch["deskLayout"],
            json!([
                { "id": "we", "type": "widget", "of": "monitor", "size": "m", "d": "d1" },
                { "id": "wf", "type": "board", "items": [{ "type": "widget", "of": "today", "size": "s", "at": [2, 0] }] },
                { "id": "wg", "type": "widget", "of": "hellox", "size": "s" }
            ])
        );
        assert_eq!(patch["capsule"], json!({ "members": [{ "key": "widget:today", "mode": "turn" }], "spin": 8 }));
        assert_eq!((patch["widgetsOff"].clone(), patch["widgetOrder"].clone(), patch["widgetSize"].clone()), (json!(["tokens"]), json!(["today"]), json!({ "today": "S" })));
        assert_eq!(patch["boardSets"].as_array().unwrap().iter().map(|s| s["id"].clone()).collect::<Vec<_>>(), [json!("s2")]);
        assert!(!patch.contains_key("lang"));
        // What it leaves passes the settings' own checks (her plugins only here).
        assert!(crate::settings::is_desk_layout(&patch["deskLayout"]) && crate::settings::is_board_sets(&patch["boardSets"]) && crate::settings::is_capsule(&patch["capsule"]));
        // A script widget that only begins like the plugin (hello_mine), never
        // made by it, is left in its places.
        let kept = json!({ "widgetsOff": ["hello_mine", "hello_x"], "deskLayout": [{ "id": "wz", "type": "widget", "of": "hello_mine", "size": "s" }] });
        let patch = without_plugin(kept.as_object().unwrap(), "hello", &widgets);
        assert_eq!(patch["widgetsOff"], json!(["hello_mine"]), "hello_x removed, hello_mine kept");
        assert!(!patch.contains_key("deskLayout"), "the person’s hello_mine tile untouched");
        // In nothing: nothing to change.
        assert!(without_plugin(json!({ "lang": "zh", "plugins": {} }).as_object().unwrap(), "hello", &widgets).is_empty());
    }

    // What her plugin scheme answers (serve): a running plugin's own files
    // and her two pages for it, each with the headers that keep it in; for
    // any other plugin, path or method, nothing of it.
    #[test]
    fn the_scheme_gives_a_running_plugin_its_own_files_alone() {
        use tauri::http::{Method, Response};
        let dir = scratch("respond");
        let plugins = dir.join("plugins");
        for id in ["hello", "sleepy"] {
            std::fs::create_dir_all(plugins.join(id)).unwrap();
            std::fs::write(plugins.join(id).join("main.js"), "waku.widget.set({})").unwrap();
        }
        let view = "<html><head><title>v</title></head><body>v</body></html>";
        std::fs::write(plugins.join("hello").join("view.html"), view).unwrap();
        std::fs::write(plugins.join("other.js"), "x").unwrap();
        // hello runs, with a view; sleepy is here but does not run.
        let view_of = |id: &str| (id == "hello").then(|| Some("view.html".to_string()));
        let get = |method: &Method, path: &str| respond(Some(&dir), method, path, view_of);
        let header = |res: &Response<Vec<u8>>, k: &str| res.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let res = get(&Method::GET, "/hello/main.js");
        assert_eq!((res.status().as_u16(), res.body().as_slice()), (200, b"waku.widget.set({})".as_slice()));
        assert_eq!(header(&res, "content-type"), "text/javascript; charset=utf-8");
        assert_eq!(header(&res, "content-security-policy"), policy("hello"));
        for (k, v) in [("x-content-type-options", "nosniff"), ("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("x-dns-prefetch-control", "off")] {
            assert_eq!(header(&res, k), v, "{k}");
        }
        // HEAD: its length, no body.
        let res = get(&Method::HEAD, "/hello/main.js");
        assert_eq!((res.status().as_u16(), header(&res, "content-length"), res.body().len()), (200, "waku.widget.set({})".len().to_string(), 0));
        // Her pages for it: its frame's first and the SDK, nothing else under __waku.
        let res = get(&Method::GET, "/hello/__waku/main.html");
        assert_eq!((header(&res, "content-type"), res.body().clone()), ("text/html; charset=utf-8".to_string(), host_page("hello").into_bytes()));
        assert_eq!(header(&res, "content-security-policy"), policy("hello"));
        assert_eq!(get(&Method::GET, "/hello/__waku/sdk.js").body().as_slice(), SDK.as_bytes());
        // Its view with her SDK first.
        assert_eq!(get(&Method::GET, "/hello/view.html").body().clone(), view_page("hello", view).into_bytes());
        for path in ["/hello/__waku/main.js", "/hello/../other.js", "/hello/%2e%2e/other.js", "/hello/missing.js", "/hello/", "/hello", "/sleepy/main.js", "/nobody/main.js", "/Hello/main.js", "/../hello/main.js", "/"] {
            assert_eq!(get(&Method::GET, path).status().as_u16(), 404, "{path}");
        }
        for method in [Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS] {
            assert_eq!(get(&method, "/hello/main.js").status().as_u16(), 405, "{method}");
        }
        assert_eq!(respond(None, &Method::GET, "/hello/main.js", view_of).status().as_u16(), 503);
        let _ = std::fs::remove_dir_all(dir);
    }
}
