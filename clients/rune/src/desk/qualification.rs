//! Read-only native qualification observations. No authority, mutations, or test shortcuts.
use serde_json::{Value, json};

use super::Desk;
use super::input::selection::Selected;

impl Desk {
    pub(crate) fn qualification_observation(&self) -> Value {
        let areas: Vec<_> = self
            .connection
            .areas
            .iter()
            .map(|(id, size)| json!({"resource": id.to_string(), "size": size}))
            .collect();
        let selection = match self.selected() {
            Selected::Nothing => json!({"state": "none"}),
            Selected::Text(text) => json!({"state": "text", "text": text}),
            Selected::TooLarge => json!({"state": "over-limit"}),
        };
        json!({
            "keyboard": self.keyboard().map(|(id, _)| id.to_string()),
            "shown": self.connection.shown.as_ref().map(|s| s.resource.to_string()),
            "layout": self.connection.layout, "areas": areas, "selection": selection,
            "runtime_window_focused": self.focused, "connection_epoch": self.connection.epoch,
            "transport": self.connection.action_transport, "machine": self.machines.current,
            "replica": self.qualification_replica(),
        })
    }

    fn qualification_replica(&self) -> Option<Value> {
        let client = self.connection.client.as_ref()?;
        let session = self.selected_entry(client)?;
        let (_, revision, doc, _) = client.organization().arrangement_document(&session.key?)?;
        let groups: Vec<_> = doc
            .groups
            .iter()
            .map(|group| {
                json!({
                    "id": format!("{:?}", group.id), "name": group.name, "tree": group.state.tree,
                })
            })
            .collect();
        Some(
            json!({"session": session.name, "revision": format!("{revision:?}"), "groups": groups}),
        )
    }
}
