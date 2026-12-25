//! The pane-occupant record of a shell or interpreter hosting an agent.

use phux_protocol::wire::frame::{RESOURCE_PANE_OCCUPANT_KEY, Scope};
use phux_terminal::agent_detect::AgentDetectEvent;
use phux_terminal_api::agent_detect::PaneOccupant;

use super::{drain, pane};
use crate::runtime::test_support::local;

/// An agent phux has no manifest for runs under a shell or interpreter
/// (`sh phux-agent-wrap.sh --name fox -- mybot`): the pane is named after
/// the name it declared, not `sh`. The pane's own program keeps its name,
/// and the detector's manifest name is no declaration.
#[tokio::test(flavor = "current_thread")]
async fn a_hosted_agent_is_named_after_its_declared_name() {
    let occupant = |fg: &str, host: bool| {
        AgentDetectEvent::Occupant(PaneOccupant {
            foreground: fg.to_owned(),
            is_pane_shell: false,
            background: false,
            password: false,
            line_mode: false,
            icon: None,
            script: None,
            host,
            group: 0,
        })
    };
    let foreground = async |declared: Option<&[u8]>, event| {
        let (state, terminal) = pane(declared);
        drain(&state, &terminal, vec![event]).await;
        let scope = Scope::Resource(terminal);
        let record = state.with(|s| s.metadata().get(&scope, RESOURCE_PANE_OCCUPANT_KEY));
        let record: serde_json::Value =
            serde_json::from_slice(&record.unwrap_or_default()).unwrap_or_default();
        record["foreground"].as_str().unwrap_or_default().to_owned()
    };
    local(async {
        let fox = Some(br#"{"name":"fox"}"#.as_slice());
        assert_eq!(foreground(fox, occupant("sh", true)).await, "fox");
        assert_eq!(foreground(None, occupant("sh", true)).await, "sh");
        assert_eq!(foreground(fox, occupant("vim", false)).await, "vim");
        let path = Some(br#"{"name":"a/b"}"#.as_slice());
        assert_eq!(foreground(path, occupant("sh", true)).await, "sh");
    })
    .await;
}

/// A wrapper that declared `fox` is killed before it clears the record: a
/// script the pane runs next, in another process group, is not named after
/// it. A new declaration binds the name to whichever host takes it up.
#[tokio::test(flavor = "current_thread")]
async fn a_declared_name_leaves_with_the_group_that_hosted_it() {
    let host = |group: i32| {
        AgentDetectEvent::Occupant(PaneOccupant {
            foreground: "sh".to_owned(),
            is_pane_shell: false,
            background: false,
            password: false,
            line_mode: false,
            icon: None,
            script: None,
            host: true,
            group,
        })
    };
    let fox = br#"{"name":"fox"}"#.as_slice();
    let (state, terminal) = pane(Some(fox));
    let scope = Scope::Resource(terminal.clone());
    let foreground = async |event| {
        drain(&state, &terminal, vec![event]).await;
        let record = state.with(|s| s.metadata().get(&scope, RESOURCE_PANE_OCCUPANT_KEY));
        let record: serde_json::Value =
            serde_json::from_slice(&record.unwrap_or_default()).unwrap_or_default();
        record["foreground"].as_str().unwrap_or_default().to_owned()
    };
    local(async {
        assert_eq!(foreground(host(10)).await, "fox");
        assert_eq!(foreground(host(11)).await, "sh", "the wrapper is gone");
        assert_eq!(foreground(host(10)).await, "fox");
        state.with_mut(|s| s.agent_records_mut().note_explicit_set(&terminal, fox));
        assert_eq!(foreground(host(11)).await, "fox", "declared again");
    })
    .await;
}
