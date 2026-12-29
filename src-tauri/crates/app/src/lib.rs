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
