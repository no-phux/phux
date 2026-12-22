//! What is kept about a pane across an upgrade: its unseen mark
//! (`phux.unseen/v1`), and what people and scripts wrote about it.

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{
    AgentEvent, PaneUnseen, RESOURCE_AGENT_KEY, RESOURCE_LINK_KEY, RESOURCE_NOTE_HISTORY_KEY,
    RESOURCE_NOTE_KEY, RESOURCE_TAGS_KEY, RESOURCE_UNSEEN_KEY, Scope,
};

use crate::state::SharedState;

fn held(state: &SharedState, pane: &WireResourceId) -> Option<PaneUnseen> {
    let scope = Scope::Resource(pane.clone());
    let value = state.with(|s| s.metadata().get(&scope, RESOURCE_UNSEEN_KEY));
    value.as_deref().and_then(PaneUnseen::decode)
}

#[test]
fn a_mark_crosses_an_upgrade_with_its_pane() {
    let state = SharedState::new();
    let (_session, pane) = state.with_mut(|s| s.seed_session("work"));
    let pane = state.with_mut(|s| s.idspace.intern_resource(pane));
    state.with_mut(|s| s.mark_unseen_event(&pane, &AgentEvent::Bell));
    let blobs: Vec<_> = state.with(|s| s.carried_pane_metadata().collect());
    let [carried] = blobs.as_slice() else {
        panic!("one mark: {blobs:?}");
    };
    assert_eq!(carried.pane, pane.local_id());
    // A pane that did not cross leaves no stray mark.
    let blob = super::validation::one_pane_blob();
    let next = SharedState::new();
    next.with_mut(|s| s.restore_pane_metadata(&blob, 4242, &carried.key, &carried.value));
    assert_eq!(held(&next, &WireResourceId::local(4242)), None);
    next.with_mut(|s| {
        s.restore_pane_metadata(&blob, blob.panes[0].wire_id, &carried.key, &carried.value);
    });
    let crossed = WireResourceId::local(blob.panes[0].wire_id);
    assert_eq!(held(&next, &crossed), Some(PaneUnseen::Bell));
}

/// Tags, links and the last notes have no other writer to put them back. What
/// a program reports for itself, such as its agent state, is left to it.
#[test]
fn what_people_wrote_about_a_pane_crosses_an_upgrade() {
    let state = SharedState::new();
    let (_session, pane) = state.with_mut(|s| s.seed_session("work"));
    let pane = state.with_mut(|s| s.idspace.intern_resource(pane));
    let scope = Scope::Resource(pane.clone());
    let written = [
        (RESOURCE_TAGS_KEY, r#"["build"]"#),
        (RESOURCE_LINK_KEY, r#"[{"target":2,"kind":"tests"}]"#),
        (RESOURCE_NOTE_KEY, r#"{"level":"info","title":"done"}"#),
        // Written after the note, whose write starts a history of its own.
        (
            RESOURCE_NOTE_HISTORY_KEY,
            r#"{"notes":[{"title":"began"},{"title":"done"}]}"#,
        ),
    ];
    state.with_mut(|s| {
        for (key, value) in written.into_iter().chain([(RESOURCE_AGENT_KEY, "{}")]) {
            let _ = s.metadata_set(&scope, key, value.as_bytes().to_vec());
        }
    });
    let mut blob = super::validation::one_pane_blob();
    blob.panes[0].wire_id = pane.local_id().unwrap_or_default();
    let blob = state.with(|s| s.with_upgrade_metadata(blob));
    let next = SharedState::new();
    next.with_mut(|s| s.restore_upgrade_metadata(&blob));
    let held = |key| next.with(|s| s.metadata().get(&scope, key));
    for (key, value) in written {
        assert_eq!(held(key).as_deref(), Some(value.as_bytes()), "{key}");
    }
    assert_eq!(held(RESOURCE_AGENT_KEY), None);

    // A pane that did not cross leaves nothing behind, nor does a key this
    // version does not carry.
    let gone = SharedState::new();
    let mut elsewhere = blob;
    elsewhere.panes[0].wire_id += 1;
    gone.with_mut(|s| s.restore_upgrade_metadata(&elsewhere));
    assert_eq!(
        gone.with(|s| s.metadata().get(&scope, RESOURCE_TAGS_KEY)),
        None
    );
}
