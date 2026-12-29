//! Notifications shared by the pet and island. The adapter chooses which
//! webviews are present and translates the event into the existing wire name.
use serde_json::{json, Value};

pub enum PageEvent {
    Update(Value),
    Quiet(bool),
    Asks(Value),
    React(Value),
    Nudge(Value),
}

impl PageEvent {
    /// A hidden pet receives the full state when shown again.
    pub fn needs_visible_pet(&self) -> bool {
        matches!(self, Self::Update(_))
    }

    pub fn into_wire(self) -> (&'static str, Value) {
        match self {
            Self::Update(payload) => ("pet:update", payload),
            Self::Quiet(on) => ("pet:quiet", json!({ "on": on })),
            Self::Asks(views) => ("pet:asks", views),
            Self::React(reaction) => ("pet:react", reaction),
            Self::Nudge(nudge) => ("pet:nudge", nudge),
        }
    }
}

#[test]
fn only_full_updates_skip_a_hidden_pet() {
    for (event, expected) in [
        (PageEvent::Update(json!(1)), "pet:update"),
        (PageEvent::Asks(json!(1)), "pet:asks"),
        (PageEvent::React(json!(1)), "pet:react"),
        (PageEvent::Nudge(json!(1)), "pet:nudge"),
    ] {
        assert_eq!(event.needs_visible_pet(), expected == "pet:update");
        assert_eq!(event.into_wire(), (expected, json!(1)));
    }
    assert_eq!(PageEvent::Quiet(true).into_wire(), ("pet:quiet", json!({ "on": true })));
}
