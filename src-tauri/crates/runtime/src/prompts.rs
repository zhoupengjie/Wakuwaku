//! Agent hooks and external programs have different replies and timeouts.
use serde_json::{json, Value};
use waku_agents::app_asks::{asked_of, undecided, Added, Reply, Store};
use waku_agents::asks::{Asks, Handed};
use waku_agents::events;
use std::sync::mpsc::{channel, Sender, Receiver};
use waku_foundation::lock::Lock;

// Codex and Antigravity wait on a prompt's hook before showing their own dialog: the panel
// holds one this long at most.
const CODEX_ASK_MS: u64 = 60 * 1000;

/// A held hook request. None drops the connection.
pub type Responder = Box<dyn FnOnce(Option<Value>) + Send>;

pub enum AppRequest {
    Replied,
    Cancelled,
    Waiting { id: u64, app: String },
    Repeated(String),
    Full(String),
}

// Both stores consume callbacks while mutating their lists. Queue the actual
// HTTP replies until the lock is released, even when a terminal settles many
// prompts at once. No worker thread or background delivery is needed.
type Delivery = Box<dyn FnOnce() + Send>;

struct Queue<T> {
    store: T,
    tx: Sender<Delivery>,
    rx: Receiver<Delivery>,
}

impl<T> Queue<T> {
    fn new(store: T) -> Self {
        let (tx, rx) = channel();
        Self { store, tx, rx }
    }

    fn change<R>(lock: &Lock<Self>, change: impl FnOnce(&mut T, &Sender<Delivery>) -> R) -> R {
        let (out, replies) = {
            let mut queue = lock.lock().unwrap();
            let Self { store, tx, rx } = &mut *queue;
            (change(store, tx), rx.try_iter().collect::<Vec<_>>())
        };
        for deliver in replies {
            deliver();
        }
        out
    }
}

pub struct Prompts {
    agents: Lock<Queue<Asks<Responder>>>,
    apps: Lock<Queue<Store<Reply>>>,
}

impl Default for Prompts {
    fn default() -> Self {
        Self {
            agents: Lock::new("asks", Queue::new(Asks::default())),
            apps: Lock::new("app_asks::STORE", Queue::new(Store::new())),
        }
    }
}

impl Prompts {
    pub fn hold(&self, agent: Option<&str>, event: Value, respond: Responder, now: u64, wait_sec: Option<u64>) -> Option<u64> {
        let mut wait = wait_sec.unwrap_or(290) * 1000;
        if matches!(agent, Some("codex" | "agy")) {
            wait = wait.min(CODEX_ASK_MS);
        }
        let event = if agent == Some("dsh") { events::dsh::for_ask(&event) } else { event };
        Queue::change(&self.agents, |agents, tx| {
            let tx = tx.clone();
            let deferred: Responder = Box::new(move |out| {
                let _ = tx.send(Box::new(move || respond(out)));
            });
            match agents.add(event, deferred, now, wait) {
                Ok(id) => Some(id),
                Err(reply) => {
                    reply(Some(json!({})));
                    None
                }
            }
        })
    }

    /// Check her deadline in the same critical section as the answer. A
    /// click can arrive just before the next tick retires an old request.
    pub fn answer_at(&self, id: u64, choice: &Value, deny: &str, now: u64) -> (bool, Vec<u64>) {
        Queue::change(&self.agents, |agents, _| {
            let expired = agents.expire(now);
            (agents.answer(id, choice, deny), expired)
        })
    }

    pub fn dismiss(&self, id: u64) -> bool {
        Queue::change(&self.agents, |agents, _| agents.dismiss(id))
    }

    pub fn dismiss_all(&self) -> usize {
        Queue::change(&self.agents, |agents, _| agents.dismiss_all())
    }

    pub fn settled(&self, event: &Value) -> Vec<u64> {
        Queue::change(&self.agents, |agents, _| agents.seen(event))
    }

    pub fn expire(&self, now: u64) -> Vec<u64> {
        Queue::change(&self.agents, |agents, _| agents.expire(now))
    }

    pub fn agents_empty(&self) -> bool {
        self.agents.lock().unwrap().store.is_empty()
    }

    pub fn agent_views(&self) -> Value {
        self.agents.lock().unwrap().store.views()
    }

    pub fn views(&self) -> Value {
        let mut views = self.agent_views();
        if let Value::Array(list) = &mut views {
            list.extend(self.apps.lock().unwrap().store.views());
        }
        views
    }

    /// Drain DSH handoffs exactly once. Never hold both queues at once.
    pub fn drain_handoffs(&self) -> (bool, Vec<Handed>) {
        let (empty, handed) = {
            let mut queue = self.agents.lock().unwrap();
            let agents = &mut queue.store;
            (agents.is_empty(), agents.take_handed())
        };
        (empty && self.apps.lock().unwrap().store.is_empty(), handed)
    }

    /// Cancellation is allowed even when prompts have since been turned off.
    pub fn take_app(&self, body: &Value, reply: Reply, enabled: bool, visible: impl FnOnce() -> bool, now: u64) -> AppRequest {
        let asked = match asked_of(body) {
            Ok(asked) => asked,
            Err(why) => {
                reply(400, json!({ "error": why }));
                return AppRequest::Replied;
            }
        };
        if asked.cancel {
            let taken = Queue::change(&self.apps, |apps, _| apps.cancel(&asked.key));
            reply(200, json!({ "ok": taken }));
            return if taken { AppRequest::Cancelled } else { AppRequest::Replied };
        }
        if !enabled || !visible() {
            reply(200, undecided(&asked.key, if enabled { "away" } else { "off" }));
            return AppRequest::Replied;
        }
        let app = asked.app.clone();
        let (id, added) = Queue::change(&self.apps, |apps, tx| {
            let tx = tx.clone();
            let deferred: Reply = Box::new(move |code, body| {
                let _ = tx.send(Box::new(move || reply(code, body)));
            });
            let id = apps.next_id();
            (id, apps.add(id, asked, deferred, now))
        });
        match added {
            Added::Waits => AppRequest::Waiting { id, app },
            Added::Again => AppRequest::Repeated(app),
            Added::Full => AppRequest::Full(app),
        }
    }

    pub fn holds_app(&self, id: u64) -> bool {
        self.apps.lock().unwrap().store.holds(id)
    }

    pub fn answer_app(&self, id: u64, action: &str, now: u64) -> bool {
        Queue::change(&self.apps, |apps, _| apps.answer(id, action, now))
    }

    pub fn dismiss_app(&self, id: u64) -> bool {
        Queue::change(&self.apps, |apps, _| apps.dismiss(id))
    }

    pub fn expire_apps(&self, now: u64) -> usize {
        Queue::change(&self.apps, |apps, _| apps.expire(now))
    }

    pub fn clear_apps(&self, reason: &str) -> usize {
        Queue::change(&self.apps, |apps, _| apps.clear(reason))
    }
}
