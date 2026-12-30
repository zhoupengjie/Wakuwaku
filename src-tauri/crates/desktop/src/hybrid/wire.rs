use serde::{Deserialize, Serialize};

pub type Adapter = (i32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Resident,
    Panel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    /// Physical desktop pixels. Displays may extend left or above the primary.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub project: String,
    pub agent: String,
    pub name: String,
    pub detail: String,
    pub mood: String,
    pub jump: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub id: u64,
    pub app: bool,
    pub source: String,
    pub title: String,
    pub detail: String,
    /// False when a summary cannot convey the whole operation or needs more input.
    pub actionable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Opaque key into the host's current task list. Never a raw window handle.
    pub key: u64,
    pub title: String,
    pub active: bool,
    pub running: bool,
    /// Some icons are still owned by Explorer and have no callback for her.
    #[serde(default = "reachable")]
    pub reachable: bool,
    /// Base64 encoded PNG, without the data URL prefix. Empty if unavailable.
    pub icon: String,
}

fn reachable() -> bool {
    true
}

impl Default for Task {
    fn default() -> Self {
        Self {
            key: 0,
            active: false,
            running: false,
            reachable: true,
            title: String::new(),
            icon: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Power {
    #[default]
    Normal,
    Battery,
    Saver,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub revision: u64,
    pub rect: Rect,
    pub scale: f32,
    pub taskbar: bool,
    pub bottom: bool,
    pub visible: bool,
    pub expanded: bool,
    /// While GPUI starts, even her first click gets immediate feedback.
    #[serde(default)]
    pub preparing: bool,
    /// The host keeps this selection across adapter changes.
    #[serde(default)]
    pub quick: bool,
    /// A small in-place status view when a full panel is unavailable.
    pub fallback: bool,
    pub dark: bool,
    pub zh: bool,
    pub power: Power,
    pub battery: Option<u8>,
    #[serde(default)]
    pub charging: bool,
    /// 0 means no animation. Never schedule a continuous frame loop.
    pub fps: u8,
    pub clock: String,
    pub date: String,
    pub down: String,
    pub up: String,
    pub mood: String,
    pub sessions: Vec<Session>,
    pub prompts: Vec<Prompt>,
    pub tasks: Vec<Task>,
    pub tray: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    Update(Box<State>),
    /// Show the task or tray cursor while Windows is held. Accept actual
    /// keyboard focus only after its release.
    Focus {
        tray: bool,
        back: bool,
    },
    Keyboard(bool),
    Ping(u64),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Toggle,
    Close,
    Settings,
    Quick(bool),
    Home {
        taskbar: bool,
        bottom: bool,
    },
    Start,
    QuickSettings,
    Calendar,
    Task(u64),
    TrayDouble(u64),
    Tray {
        key: u64,
        right: bool,
    },
    Jump(String),
    /// Unsupported requests may always be returned to the client's own UI.
    Dismiss {
        id: u64,
        app: bool,
    },
    Answer {
        id: u64,
        app: bool,
        allow: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    /// Sent from the UI thread after the first paint, and again on layout changes.
    Painted {
        revision: u64,
        hwnd: isize,
        adapter: Option<Adapter>,
        presents: u64,
    },
    Pong(u64),
    Input(Action),
    Failed,
}
