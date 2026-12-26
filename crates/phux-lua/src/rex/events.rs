//! A script's events, and which it hears.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::host::{Args, HostEvent, Listen};

/// Which sessions' events a script hears.
#[derive(Debug, Clone)]
pub(crate) struct Filter(Option<HashSet<String>>);

impl Filter {
    /// The filter for a `listen` call.
    pub(crate) fn new(listen: &Listen) -> Self {
        match listen {
            Listen::All => Self(None),
            Listen::Sessions(ids) => Self(Some(ids.iter().map(|id| bare(id).to_owned()).collect())),
        }
    }

    /// Whether events of the session `id` are heard. Server events, with no
    /// session, always are.
    pub(crate) fn hears(&self, id: Option<&str>) -> bool {
        match (&self.0, id) {
            (None, _) | (_, None) => true,
            (Some(set), Some(id)) => set.contains(bare(id)),
        }
    }

    /// Whether `event` gets through. Server events, such as a new session,
    /// always do.
    pub(crate) fn admits(&self, event: &HostEvent) -> bool {
        SERVER_EVENTS.contains(&event.name.as_str()) || self.hears(event.session_id.as_deref())
    }
}

/// Rex's server events, heard whatever sessions a script listens to.
const SERVER_EVENTS: &[&str] = &["session_created", "session_destroyed"];

fn bare(id: &str) -> &str {
    id.strip_prefix("session:").unwrap_or(id)
}

fn fields(value: Value) -> Args {
    match value {
        Value::Object(map) => map,
        _ => Args::new(),
    }
}

/// An event with its fields.
pub(crate) fn event(
    name: &str,
    session: Option<String>,
    block: Option<String>,
    value: Value,
) -> HostEvent {
    HostEvent {
        name: name.to_owned(),
        session_id: session,
        block_id: block,
        fields: fields(value),
    }
}

/// `terminal.child_exited`'s fields.
pub(crate) fn exited(code: i32) -> Value {
    if code == 0 {
        json!({ "exit_code": 0 })
    } else {
        json!({ "exit_code": code, "error": format!("exit status {code}") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_hear_listed_sessions_and_server_events() {
        let filter = Filter::new(&Listen::Sessions(vec!["session:a".into()]));
        assert!(filter.hears(Some("session:a")));
        assert!(filter.hears(Some("a")));
        assert!(!filter.hears(Some("session:b")));
        assert!(filter.hears(None));
        assert!(Filter::new(&Listen::All).hears(Some("session:b")));
    }
}
