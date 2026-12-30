use super::*;
use crate::prompts::AppRequest;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use waku_foundation::lock::none_held;

fn runtime() -> Runtime {
    let hub = agent_hub::Hub::with_token("test".into(), "test.token".into(), 0);
    Runtime::new(Map::new(), hub)
}

fn request() -> Value {
    json!({ "id": "a", "app": "Example", "title": "Run tests?", "expires": 10 })
}

#[test]
fn settings_snapshots_survive_concurrent_changes() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = runtime();
    let before = runtime.config();
    std::thread::scope(|scope| {
        scope.spawn(|| runtime.keep_settings(dir.path(), |v| { v.insert("dnd".into(), json!(true)); }));
        scope.spawn(|| runtime.keep_settings(dir.path(), |v| { v.insert("lang".into(), json!("en")); }));
    });
    let now = runtime.config();
    assert!(!before.dnd);
    assert!(now.dnd);
    assert_eq!(now.lang.as_deref(), Some("en"));
    let saved = data::load(dir.path());
    assert_eq!(saved["dnd"], true);
    assert_eq!(saved["lang"], "en");
}

#[test]
fn a_reply_can_read_the_panel_and_only_one_decision_wins() {
    let first = Arc::new(Prompts::default());
    let other = Prompts::default();
    let count = Arc::new(AtomicUsize::new(0));
    let replies = count.clone();
    let panel = first.clone();
    let reply = Box::new(move |status: u16, _: Value| {
        none_held("app request reply");
        assert_eq!(status, 200);
        assert_eq!(panel.views(), json!([]));
        replies.fetch_add(1, Ordering::SeqCst);
    });
    let AppRequest::Waiting { id, .. } = first.take_app(&request(), reply, true, || true, 0) else { panic!() };
    assert_eq!(other.views(), json!([]));
    assert!(first.holds_app(id));
    let ready = std::sync::Barrier::new(3);
    std::thread::scope(|scope| {
        scope.spawn(|| { ready.wait(); first.answer_app(id, "allow", 10_000); });
        scope.spawn(|| { ready.wait(); first.expire_apps(10_000); });
        scope.spawn(|| {
            ready.wait();
            let cancel = json!({ "id": "a", "cancel": true });
            first.take_app(&cancel, Box::new(|status, _| assert_eq!(status, 200)), false, || panic!(), 10_000);
        });
    });
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(!first.answer_app(id, "deny", 11_000));
}

#[test]
fn an_external_program_gets_an_immediate_reply_when_the_panel_cannot_ask() {
    for (on, reason) in [(false, "off"), (true, "away")] {
        let prompts = Prompts::default();
        let reply = Box::new(move |code: u16, body: Value| {
            assert_eq!(code, 200);
            assert_eq!(body, json!({ "id": "a", "decision": null, "reason": reason }));
        });
        assert!(matches!(prompts.take_app(&request(), reply, on, || false, 0), AppRequest::Replied));
        assert_eq!(prompts.views(), json!([]));
    }
}

#[test]
fn codex_waits_at_most_a_minute_and_releases_the_request_once() {
    let prompts = Prompts::default();
    let (send, got) = mpsc::channel();
    let event = json!({ "agent": "codex", "hook_event_name": "PermissionRequest",
        "session_id": "test", "tool_name": "Bash", "tool_input": { "command": "echo ok" } });
    let id = prompts.hold(Some("codex"), event, Box::new(move |v| {
        none_held("hook request reply");
        send.send(v).unwrap();
    }), 200, Some(290)).unwrap();
    assert!(prompts.expire(60_199).is_empty());
    assert_eq!(prompts.expire(60_200), [id]);
    assert_eq!(got.try_recv().unwrap(), Some(json!({})));
    assert!(!prompts.dismiss(id));
    assert!(prompts.agents_empty());
}

#[test]
fn an_agent_answer_cannot_race_past_her_deadline() {
    for (sent, accepted) in [(1_099, true), (1_100, false), (1_101, false)] {
        let prompts = Prompts::default();
        let (send, got) = mpsc::channel();
        let event = json!({"hook_event_name":"PermissionRequest","session_id":"test",
            "tool_name":"Bash","tool_input":{"command":"echo ok"}});
        let id = prompts.hold(None, event, Box::new(move |v| {
            none_held("timed hook reply");
            send.send(v).unwrap();
        }), 100, Some(1)).unwrap();
        let (answered, expired) = prompts.answer_at(id, &json!({"action":"allow"}), "no", sent);
        assert_eq!(answered, accepted);
        assert_eq!(expired, if accepted { vec![] } else { vec![id] });
        let reply = got.try_recv().unwrap().unwrap();
        if accepted {
            assert_eq!(reply["hookSpecificOutput"]["decision"]["behavior"], "allow");
        } else {
            assert_eq!(reply, json!({}));
        }
        assert!(prompts.agents_empty());
        assert!(!prompts.dismiss(id));
        assert!(got.try_recv().is_err());
    }
}

#[test]
fn returning_a_dsh_prompt_to_its_window_has_one_effect() {
    let prompts = Prompts::default();
    let event = json!({
        "hook_event_name": "PermissionRequest", "session_id": "test-dsh", "agent": "dsh",
        "tool_name": "write", "tool_input": { "file_path": "example.txt", "content": "test" },
        "tool_use_id": "call_1", "permission_id": "9-1", "answerable": true
    });
    let id = prompts.hold(Some("dsh"), event, Box::new(|_| {}), 0, None).unwrap();
    assert!(prompts.dismiss(id));
    assert_eq!(prompts.drain_handoffs().1.len(), 1);
    assert!(prompts.drain_handoffs().1.is_empty());
}

#[test]
fn a_session_and_its_jump_target_are_one_snapshot() {
    use agent_core::event::Kind;
    let runtime = runtime();
    let ev = AgentEvent {
        agent: Agent::Claude, session: "one".into(), within: false, cwd: None,
        turn: None, title: None, reply: None, kind: Kind::Working,
    };
    let chain = vec![(7, 100)];
    assert!(runtime.apply(&ev, Some(chain.clone()), 1000).unwrap().redraw);
    let snapshot = runtime.sessions.snapshot(1001);
    assert_eq!(snapshot.now["id"], snapshot.sessions[0]["id"]);
    assert_eq!(snapshot.now["mood"], "working");
    let targets = runtime.sessions.jump_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].2, chain);
    assert_eq!(targets[0].0, snapshot.now["id"]);
    assert_eq!(targets[0].1, snapshot.now["mood"]);
}
