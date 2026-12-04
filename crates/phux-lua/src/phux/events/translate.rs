//! phux watch events in Rex's event names, without I/O.

use std::collections::HashSet;

use phux_protocol::ids::{ResourceKind, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, ArrangementOwner};
use serde_json::{Value, json};

use crate::host::{Args, HostEvent, Listen};

/// Which sessions' events a script hears.
#[derive(Debug, Clone)]
pub(super) struct Filter(Option<HashSet<String>>);

impl Filter {
    /// The filter for a `listen` call.
    pub(super) fn new(listen: &Listen) -> Self {
        match listen {
            Listen::All => Self(None),
            Listen::Sessions(ids) => Self(Some(ids.iter().map(|id| bare(id).to_owned()).collect())),
        }
    }

    /// Whether events of the session `id` are heard. Server events, with no
    /// session, always are.
    pub(super) fn hears(&self, id: Option<&str>) -> bool {
        match (&self.0, id) {
            (None, _) | (_, None) => true,
            (Some(set), Some(id)) => set.contains(bare(id)),
        }
    }

    /// Whether `event` gets through. Server events, such as a new session,
    /// always do.
    pub(super) fn admits(&self, event: &HostEvent) -> bool {
        SERVER_EVENTS.contains(&event.name.as_str()) || self.hears(event.session_id.as_deref())
    }
}

/// Rex's server events, heard whatever sessions a script listens to.
const SERVER_EVENTS: &[&str] = &["session_created", "session_destroyed"];

fn bare(id: &str) -> &str {
    id.strip_prefix("session:").unwrap_or(id)
}

/// The Rex id of the session with key `key`.
pub(super) fn session_key_id(key: &SessionKey) -> String {
    format!("session:{key}")
}

fn fields(value: Value) -> Args {
    match value {
        Value::Object(map) => map,
        _ => Args::new(),
    }
}

/// An event with its fields.
pub(super) fn event(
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

/// The Rex events one phux event means. `block` and `session` are the
/// ids of the Terminal it concerns and the session that holds it.
pub(super) fn translate(
    agent: &AgentEvent,
    block: Option<&str>,
    session: Option<&str>,
) -> Vec<HostEvent> {
    if let Some(event) = server_event(agent) {
        return vec![event];
    }
    let (Some(block), session) = (block, session.map(str::to_owned)) else {
        return Vec::new();
    };
    let on_block =
        |name: &str, value: Value| event(name, session.clone(), Some(block.to_owned()), value);
    match agent {
        AgentEvent::ResourceSpawned {
            kind: ResourceKind::Terminal,
            ..
        } => vec![on_block("block_created", json!({ "block_id": block }))],
        AgentEvent::ResourceClosed { exit_status } => {
            let mut out = Vec::new();
            if let Some(code) = exit_status {
                out.push(on_block("terminal.child_exited", exited(*code)));
            }
            out.push(on_block("block_closed", json!({ "block_id": block })));
            out
        }
        AgentEvent::TitleChanged { title } => {
            vec![on_block(
                "terminal.title_changed",
                json!({ "title": title }),
            )]
        }
        AgentEvent::CwdChanged { cwd } => {
            vec![on_block("terminal.pwd_changed", json!({ "pwd": cwd }))]
        }
        AgentEvent::Bell => vec![on_block("terminal.bell", json!({}))],
        _ => Vec::new(),
    }
}

/// `terminal.child_exited`'s fields.
fn exited(code: i32) -> Value {
    if code == 0 {
        json!({ "exit_code": 0 })
    } else {
        json!({ "exit_code": code, "error": format!("exit status {code}") })
    }
}

/// The Rex event for a phux event about a whole session.
fn server_event(agent: &AgentEvent) -> Option<HostEvent> {
    Some(match agent {
        AgentEvent::SessionCreated { session, name, .. } => {
            let id = session_key_id(session);
            event(
                "session_created",
                Some(id.clone()),
                None,
                json!({ "session": { "session_id": id, "label": name } }),
            )
        }
        AgentEvent::SessionDeleted { session, .. } => {
            let id = session_key_id(session);
            event(
                "session_destroyed",
                Some(id.clone()),
                None,
                json!({ "session_id": id }),
            )
        }
        AgentEvent::SessionRenamed { session, name, .. } => event(
            "session_label_changed",
            Some(session_key_id(session)),
            None,
            json!({ "label": name }),
        ),
        AgentEvent::ArrangementChanged {
            owner: ArrangementOwner::Session(session),
            revision,
            ..
        } => event(
            "session_view_changed",
            Some(session_key_id(session)),
            None,
            json!({ "revision": revision.map_or(0, phux_protocol::ids::Revision::get) }),
        ),
        _ => return None,
    })
}

/// A session's windows: group id and label, in order.
pub(super) type Windows = Vec<([u8; 16], String)>;

/// The window events between two readings of a session's windows.
pub(super) fn window_events(
    session: &str,
    token: &str,
    old: &Windows,
    new: &Windows,
) -> Vec<HostEvent> {
    let id = |group: &[u8; 16]| super::super::ids::window_id(token, group);
    let mut out = Vec::new();
    for (group, label) in new {
        match old.iter().find(|(old_group, _)| old_group == group) {
            None => out.push(event(
                "window_created",
                Some(session.to_owned()),
                None,
                json!({ "window_id": id(group), "label": label }),
            )),
            Some((_, old_label)) if old_label != label => out.push(event(
                "window_label_changed",
                Some(session.to_owned()),
                None,
                json!({ "window_id": id(group), "label": label }),
            )),
            Some(_) => {}
        }
    }
    for (group, _) in old {
        if !new.iter().any(|(new_group, _)| new_group == group) {
            out.push(event(
                "window_closed",
                Some(session.to_owned()),
                None,
                json!({ "window_id": id(group) }),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_events_take_rex_names() {
        let title = translate(
            &AgentEvent::TitleChanged {
                title: "vim".into(),
            },
            Some("block:3"),
            Some("session:k"),
        );
        assert_eq!(title.len(), 1);
        assert_eq!(title[0].name, "terminal.title_changed");
        assert_eq!(title[0].block_id.as_deref(), Some("block:3"));
        assert_eq!(title[0].session_id.as_deref(), Some("session:k"));
        assert_eq!(title[0].fields["title"], "vim");

        let pwd = translate(
            &AgentEvent::CwdChanged { cwd: "/tmp".into() },
            Some("block:3"),
            None,
        );
        assert_eq!(pwd[0].name, "terminal.pwd_changed");
        assert_eq!(pwd[0].fields["pwd"], "/tmp");

        let closed = translate(
            &AgentEvent::ResourceClosed {
                exit_status: Some(2),
            },
            Some("block:3"),
            None,
        );
        let names: Vec<&str> = closed.iter().map(|event| event.name.as_str()).collect();
        assert_eq!(names, ["terminal.child_exited", "block_closed"]);
        assert_eq!(closed[0].fields["exit_code"], 2);
        // A block event needs its block.
        assert!(translate(&AgentEvent::Bell, None, None).is_empty());
    }

    #[test]
    fn window_changes_become_window_events() {
        let old: Windows = vec![([1; 16], "a".into()), ([2; 16], "b".into())];
        let new: Windows = vec![([1; 16], "renamed".into()), ([3; 16], "c".into())];
        let names: Vec<String> = window_events("session:k", "k", &old, &new)
            .into_iter()
            .map(|event| event.name)
            .collect();
        assert_eq!(
            names,
            ["window_label_changed", "window_created", "window_closed"]
        );
    }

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
