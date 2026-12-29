// Effects of resource installation on the desktop and its asset scope.
use std::path::Path;

use serde_json::{json, Value};
use tauri::Manager;
pub use waku_addons::packs::*;

use crate::{paper, shared, Shared};

impl PackHost for Shared {
    fn dir(&self) -> &Path { &self.dir }
    fn lang(&self) -> &'static str { Shared::lang(self) }
    fn pet(&self) -> Value { self.config().pet.clone() }
    fn set_pet(&self, id: String) { shared(&self.app).change(json!({ "pet": id })); }
    fn wallpaper(&self) -> Value { paper::now() }
    fn set_picture(&self, path: &str) -> bool { paper::set_picture(path) }
    fn allow_previews(&self, dir: &Path) { let _ = self.app.asset_protocol_scope().allow_directory(dir, true); }
    fn log(&self, line: &str) { Shared::log(self, line) }
    fn redraw(&self) { Shared::redraw(self); }
}
