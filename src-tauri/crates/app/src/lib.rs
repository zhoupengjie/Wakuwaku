//! Services owned by one application, independent of the window host.
//! Adapters supply the clock, data directory and effects on her pages.
pub mod preferences;
pub mod plugins;
mod widgets;

use waku_connections::connection;
use waku_foundation::lock::Lock;
use waku_runtime::Runtime;
use waku_widgets::{Today, Widgets};

pub struct Services {
    pub runtime: Runtime,
    pub widgets: Lock<Widgets>,
    pub today: Lock<Today>,
    pub plugins: waku_plugins::Service,
    #[cfg(feature = "mail")]
    pub mail: waku_mail::Service,
    pub activity: connection::Activity,
}

impl Services {
    /// Bring up her services even if the hub token cannot be kept. With
    /// an ephemeral token no external client can use /v1 on that run.
    pub fn open(
        dir: &std::path::Path,
        settings: serde_json::Map<String, serde_json::Value>,
        date: &str,
    ) -> (Self, Option<std::io::Error>) {
        let today = Today::load(dir, date);
        let folder = dir.join("agent-hub");
        let now = waku_foundation::now_ms();
        let (hub, failed) = match agent_hub::Hub::open(&folder, now) {
            Ok(hub) => (hub, None),
            Err(e) => (agent_hub::Hub::with_token(agent_hub::new_token(), folder.join("token"), now), Some(e)),
        };
        (Self::new(Runtime::new(settings, hub), today), failed)
    }

    pub fn new(runtime: Runtime, today: Today) -> Self {
        Self {
            runtime,
            widgets: Lock::new("widgets", Widgets::default()),
            today: Lock::new("today", today),
            plugins: waku_plugins::Service::default(),
            #[cfg(feature = "mail")]
            mail: waku_mail::Service::default(),
            activity: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests;
