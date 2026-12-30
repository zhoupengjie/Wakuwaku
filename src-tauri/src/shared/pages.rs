// Read-only page snapshots, pending prompts and redraw delivery.
use super::*;

impl Shared {
    // Everything the pages draw from.
    pub fn payload(&self) -> Value {
        let Snapshot { mut now, second, sessions: list } = self.services.runtime.sessions.snapshot(now_ms());
        let config = self.config();
        let id = config.pet.as_str().unwrap_or("");
        let found = data::pets(&self.dir);
        let sprite = found.iter().find(|p| p.id == id);
        let (temp, settings_open) = {
            let isl = self.island.lock().unwrap();
            (isl.temp, isl.settings_open)
        };
        now["config"] = Value::Object(config.map().clone());
        now["lang"] = json!(self.lang());
        now["sprite"] = sprite.map_or(Value::Null, |p| json!(p.url()));
        now["spriteVersion"] = json!(sprite.map_or(2, |p| p.version));
        // The next session that wants something, for the island's second bubble.
        now["second"] = json!(second);
        // Every session, the one shown first: the open island lists the others.
        now["list"] = list;
        // The island risen only for the settings, and whether they are open:
        // then the island holds any prompt.
        now["islandTemp"] = json!(temp);
        now["settingsOpen"] = json!(settings_open);
        now["quiet"] = json!(self.is_quiet());
        // An app full screen on her display: no flow light's ring then, the
        // dot alone (island-ring.ts cue; pet:full-screen as it changes).
        now["fullScreen"] = json!(self.is_fullscreen());
        // Her window up on the desktop: she says it herself there, a prompt
        // over her head, and her home does not open for it (panel.ts holderOf).
        now["herUp"] = json!(pet::is_shown(self));
        // Whether a blur of what is behind the island can be put under it
        // (backplate.rs): Windows 11, transparency effects on.
        now["plate"] = json!(backplate::available());
        // Windows' mode, for her island's look at the top of the screen (the
        // taskbar hears it from taskbar/, taskbar:look).
        if self.home() != "taskbar" {
            now["winLight"] = json!(wallpaper::look().0);
            // The side of the top of the screen her island's window is at
            // (islandPos, zhoupengjie/Wakuwaku#59): the page lays it out there.
            now["islandAt"] = json!(island::side(self).name());
            // The edge of the screen it is along (islandEdge,
            // zhoupengjie/Wakuwaku#105): the top, or the bottom, over
            // Windows' own taskbar shown there, whose thickness (physical
            // px; 0 with none) the page centres the closed island in.
            now["islandEdge"] = json!(island::edge_name(self));
            now["islandStrip"] = json!(island::strip_under(self));
            // The island inside Windows' taskbar (embed.rs): the page lays
            // the island about islandMx (physical px from the window's left,
            // where its capsule lies in the strip), and keeps the capsule's
            // width within the room it has there (islandRoom, physical px; 0
            // none; anchor.ts capsuleWidth).
            let (embedded, mx, room) = island::embedding(self);
            now["islandEmbed"] = json!(embedded);
            now["islandMx"] = json!(mx);
            now["islandRoom"] = json!(room);
        }
        // The widgets that have something to say: those on take their turns
        // in the island while nothing needs you; any may be on the taskbar.
        now["widgets"] = self.widgets_said();
        // Nothing connected (Claude Code, Codex, Antigravity): the island
        // says so, naming those on this computer, and a press on it opens
        // the settings where they are (island.ts).
        let unconnected = !connection::seems_connected();
        now["unconnected"] = json!(unconnected);
        if unconnected {
            now["tools"] = json!(connection::tools_here());
        }
        now
    }

    pub(crate) fn to_pages(&self, event: PageEvent) {
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::refresh() { return; }
        // Her window hidden (she is home) hears no updates: it gets the
        // whole state as it shows (pet.rs apply_visibility).
        let pet_hears = !event.needs_visible_pet() || pet::is_up(self);
        let (event, payload) = event.into_wire();
        for label in ["pet", "island"] {
            if label == "pet" && !pet_hears {
                continue;
            }
            let _ = self.app.emit_to(label, event, payload.clone());
        }
    }

    // The mood or the settings changed: the pages, the tray, the settings.
    pub fn redraw(&self) {
        #[cfg(all(windows, feature = "hybrid"))]
        if crate::hybrid::refresh() {
            tray::refresh(self);
            return;
        }
        self.to_pages(PageEvent::Update(self.payload()));
        tray::refresh(self);
        self.push_settings();
        // The desktop's widgets (desk/), their words.
        desk::push_widgets(self);
    }

    // Only a widget's words changed (the monitor's readings every couple of
    // seconds): the island's widgets alone, not the whole state to both
    // pages, the tray and the settings.
    pub fn redraw_widgets(&self) {
        let _ = self.app.emit_to("island", "pet:widgets", json!({ "widgets": self.widgets_said() }));
        self.push_settings();
        desk::push_widgets(self);
    }

    // What the prompt panel shows: the agents' prompts, then the codes and
    // links come by mail (mail/codes.rs), which never stand before a prompt.
    pub fn asks_views(&self) -> Value {
        let views = self.services.runtime.prompts.views();
        #[cfg(feature = "mail")]
        let views = {
            let mut views = views;
            if let Value::Array(list) = &mut views {
                list.extend(mail::codes::views());
            }
            views
        };
        views
    }

    // The prompts waiting changed.
    pub fn push_asks(&self) {
        let (none, handed) = self.services.runtime.prompts.drain_handoffs();
        #[cfg(feature = "mail")]
        let none = none && mail::codes::is_empty();
        let views = self.asks_views();
        // DeepSeek Harness's handed back to its own window: its session waits
        // to be answered there (asks.rs handed_event), as her line says and
        // the apps listening are told.
        for handed in &handed {
            let ev = asks::handed_event(handed);
            self.services.runtime.hub.publish(&ev, now_ms());
            self.apply_event(&ev, None);
        }
        self.to_pages(PageEvent::Asks(views));
        self.push_settings();
        // Her taskbar on the other displays says how many wait (bars.rs);
        // her island risen for them goes once they are answered.
        bars::refresh(self);
        if none {
            island::asks_answered(&shared(&self.app));
        }
    }

    // The open settings follow what happens, a few times a second at most.
    pub fn push_settings(&self) {
        if !self.settings_open() || self.push_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let sh = shared(&self.app);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            sh.push_pending.store(false, Ordering::SeqCst);
            let _ = sh.app.emit_to("island", "settings:changed", settings::snapshot(&sh));
        });
    }
}
