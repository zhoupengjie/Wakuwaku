//! Starting, replacing and recovering an installed copy without a UI dependency.
use std::{path::Path, sync::Arc};
use waku_foundation::{lock, now_ms, spawn_named};
use waku_i18n as i18n;
use waku_network::proxy;
use waku_platform::detach;
#[cfg(windows)]
use waku_platform::win32;
use waku_runtime::{PageEvent, Runtime};
use waku_settings::{config::Config, data};
use waku_shell::{logon, shell};

pub mod crash;
pub mod starts;
pub mod updates;

/// The desktop delivers her reminders and handles an orderly shutdown.
pub trait Host: Send + Sync + 'static {
    fn dir(&self) -> &Path;
    fn config(&self) -> Arc<Config>;
    fn runtime(&self) -> &Runtime;
    /// Only a compatible build may replace herself with a public asset.
    fn accepts_release(&self) -> bool;
    fn restart_flags(&self) -> &'static [&'static str] { &[] }
    fn is_visible(&self) -> bool;
    fn lang(&self) -> &'static str;
    fn log(&self, line: &str);
    fn change(self: &Arc<Self>, patch: serde_json::Value);
    fn push_settings(&self);
    fn to_pages(&self, event: PageEvent);
    fn quit(self: &Arc<Self>, how: data::Quit, why: &str);
    fn run_on_main(&self, action: impl FnOnce() + Send + 'static);
}
