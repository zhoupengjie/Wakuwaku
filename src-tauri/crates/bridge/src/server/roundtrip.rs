//! Run her actual loopback routes with no windows, credentials or installed hooks.
use super::*;
use crate::{connection, data, Ready, Runtime};
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Desktop {
    runtime: Runtime,
    activity: connection::Activity,
    port: u16,
    alerts: AtomicUsize,
}

impl Host for Desktop {
    fn runtime(&self) -> &Runtime { &self.runtime }
    fn activity(&self) -> &connection::Activity { &self.activity }
    fn port(&self) -> u16 { self.port }
    fn ready(&self) -> Ready { Ready { pet: true, island: false, waiting: true } }
    fn log(&self, _: &str) {}
    fn push_asks(&self) {}
    fn alert(&self) { self.alerts.fetch_add(1, Ordering::SeqCst); }
    fn asks_seen(&self) -> bool { true }
    fn redraw(&self) { unreachable!() }
    fn apply_event(&self, _: &AgentEvent, _: Option<waku_foundation::Chain>) -> bool { unreachable!() }
    fn push_settings(&self) { unreachable!() }
    fn put_widget(&self, _: &Value) -> Result<(), &'static str> { unreachable!() }
    fn come_home(self: &Arc<Self>) { unreachable!() }
    fn accept_sensors(&self, _: &Value) -> bool { unreachable!() }
    fn quit(self: &Arc<Self>, _: data::Quit, _: &str) { unreachable!() }
    fn debug_windows(&self) -> (Value, Value) { unreachable!() }
    fn evaluate(&self, _: &str, _: &str) -> Option<Value> { unreachable!() }
    fn walk(&self, _: f64, _: f64) -> bool { unreachable!() }
    fn hold_still(&self, _: &str, _: u64) -> bool { unreachable!() }
}

fn setup() -> (Server, Arc<Desktop>) {
    let server = crate::listen(0).unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    assert!(addr.ip().is_loopback());
    let hub = agent_hub::Hub::with_token("test".into(), "test.token".into(), 0);
    let runtime = Runtime::new(waku_settings::config::defaults(), hub);
    (server, Arc::new(Desktop { runtime, activity: Default::default(), port: addr.port(), alerts: AtomicUsize::new(0) }))
}

fn send(server: &Server, sh: &Arc<Desktop>, method_path: &str, body: &str) -> TcpStream {
    let mut client = TcpStream::connect(("127.0.0.1", sh.port)).unwrap();
    let timeout = Duration::from_secs(5);
    client.set_read_timeout(Some(timeout)).unwrap();
    write!(client, "{method_path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", sh.port, body.len()).unwrap();
    let req = server.recv_timeout(timeout).unwrap().expect("an incoming request");
    assert!(turned_away(&req).is_none());
    let (hooks, _) = std::sync::mpsc::sync_channel(1);
    handle(sh, req, false, &hooks);
    client
}

fn response(mut client: TcpStream, expected: u16) -> Value {
    let mut raw = String::new();
    client.read_to_string(&mut raw).unwrap();
    let (headers, body) = raw.split_once("\r\n\r\n").unwrap();
    assert_eq!(headers.split_whitespace().nth(1).unwrap().parse::<u16>().unwrap(), expected);
    serde_json::from_str(body).unwrap()
}

#[test]
fn a_listener_can_be_ready_before_the_island_is() {
    let (server, sh) = setup();
    let status = response(send(&server, &sh, "GET /health", ""), 200);
    assert_eq!(status["ready"], json!({ "pet": true, "island": false }));
    assert_eq!(status["waiting"], true);
    assert_eq!(status["runtime"], "tauri");
    assert!(status.get("settings").is_none());
    response(send(&server, &sh, "POST /debug/walk", "{}"), 404);
}

#[test]
fn one_approval_answers_the_client_and_a_repeat_without_a_second_alert() {
    let (server, sh) = setup();
    let body = json!({ "id": "roundtrip", "app": "Test", "title": "Run tests?" }).to_string();
    let first = send(&server, &sh, "POST /ask", &body);
    let prompts = &sh.runtime.prompts;
    let id = prompts.views()[0]["id"].as_u64().unwrap();
    assert!(prompts.answer_app(id, "allow", now_ms()));
    let decision = response(first, 200);
    assert_eq!(decision, json!({ "id": "roundtrip", "decision": "allow" }));
    assert!(!prompts.answer_app(id, "deny", now_ms()));
    let repeated = response(send(&server, &sh, "POST /ask", &body), 200);
    assert_eq!(repeated, json!({ "id": "roundtrip", "decision": "allow", "again": true }));
    assert_eq!(sh.alerts.load(Ordering::SeqCst), 1);
    assert_eq!(prompts.views(), json!([]));
}
