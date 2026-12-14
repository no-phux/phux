//! Lab-off compose retirement (desktop + native iOS), disconnected layout/phone
//! tree pruning with unrelated `wanted` preservation, and synchronous
//! retirement on selection change and connection replacement.

use std::time::Instant;

use opencode_kit::model::{Message, Pending};
use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::CommandValue;
use phux_wire_fixtures::command_value;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;

use super::*;
use crate::features::opencode::compose::Outgoing;
use crate::test_support::PHONE;

fn basic_endpoint(password: &str) -> EndpointAnswer {
    EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "opencode".to_owned(),
        url: "http://127.0.0.1:9".to_owned(),
        port: 9,
        auth: EndpointAuth::Basic {
            username: "opencode".to_owned(),
            password: EndpointSecret::new(password.to_owned()),
        },
    })
}

fn connect_credential(replica: &Replica, rt: &mut Runtime<Desk>, password: &str) {
    let request = asked(replica)[0];
    let value = CommandValue::AgentEndpoint(Box::new(basic_endpoint(password)));
    replica.client.feed(command_value(request, value)).unwrap();
    until(rt, |d| d.features.opencode.live.holds_credential());
}

fn seed_compose_state(rt: &mut Runtime<Desk>, draft: &str) {
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new(draft);
        let compose = &mut d.features.opencode.compose;
        compose.outgoing.insert(
            NATIVE.to_owned(),
            Outgoing::Sending {
                id: "msg_1".to_owned(),
                lane: super::super::super::live::ReceiptLane {
                    pane: agent(),
                    generation: 1,
                },
                text: "in flight".to_owned(),
                files: Vec::new(),
                busy: false,
            },
        );
        compose.pending.push(Pending::Permission {
            id: "per_lab".to_owned(),
            session: NATIVE.to_owned(),
            action: "bash".to_owned(),
            resources: vec!["ls".to_owned()],
            message: "Run ls".to_owned(),
            input: Vec::new(),
            can_save: false,
            required: false,
        });
        compose
            .note
            .insert(NATIVE.to_owned(), "stale error note".to_owned());
    });
}

#[test]
fn lab_off_clears_connection_scoped_compose_state_preserves_draft_and_works_on_native() {
    let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");

    for native in [false, true] {
        let replica = endpoint_server();
        list_agent(&replica.client, &replica.terminal, "opencode");
        let mut desk = replica.window();
        if native {
            desk = desk.with_phone(true);
            desk.settings_open = false;
            desk.native = Some(crate::mobile::Platform::test());
        }
        replica.show(&mut desk);
        desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
        let size = if native { PHONE } else { SIZE };
        let mut rt =
            crate::test_support::runtime(desk, crate::ui::view, size, rune::Env::new(true, SCALE));
        rt.on_key = Some(Desk::key);
        settle(&mut rt);

        rt.update(|d, _| {
            d.features.opencode.merge(
                NATIVE.to_owned(),
                vec![Message::User {
                    id: "m_lab".to_owned(),
                    text: "Transcript cleared on lab-off".to_owned(),
                }],
            );
            d.show(&agent(), "work");
        });
        settle(&mut rt);
        connect_credential(&replica, &mut rt, "lab-off-secret");
        seed_compose_state(&mut rt, "Keep my same-source draft");

        // Toggle lab OFF: synchronous eviction & state clear.
        rt.update(|d, _| d.toggle_lab(lab));

        assert_eq!(
            rt.state.shown_resource(),
            Some(&replica.terminal),
            "native={native}: lab-off returns synchronously to live parent terminal"
        );
        let oc = &rt.state.features.opencode;
        assert!(!oc.live.holds_credential(), "native={native}");
        assert!(
            oc.sessions.is_empty(),
            "native={native}: transcript cleared"
        );
        assert!(oc.compose.outgoing.is_empty(), "native={native}");
        assert!(oc.compose.pending.is_empty(), "native={native}");
        assert!(oc.compose.note.is_empty(), "native={native}");
        assert_eq!(
            oc.compose.draft_for(NATIVE),
            Some("Keep my same-source draft"),
            "native={native}: unsent same-source draft preserved on lab-off"
        );

        // Re-enabling the lab must not replay stale transcript/outgoing/pending state.
        rt.update(|d, _| d.toggle_lab(lab));
        rt.update(|d, _| d.show(&agent(), "work"));
        settle(&mut rt);
        let oc = &rt.state.features.opencode;
        assert!(oc.sessions.is_empty(), "native={native}: no replay");
        assert!(oc.compose.outgoing.is_empty(), "native={native}: no replay");
        assert!(oc.compose.pending.is_empty(), "native={native}: no replay");
        assert!(
            oc.compose.unconfirmed(NATIVE),
            "native={native}: retain the delivery warning without a live write"
        );
        assert_eq!(
            rt.state.composer_edit().text,
            "Keep my same-source draft",
            "native={native}: draft still ready after lab re-enable"
        );
    }
}

#[test]
fn disconnected_retire_clears_stale_layout_and_phone_tree_and_respects_unrelated_wanted() {
    let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");
    let replica = endpoint_server();
    list_agent(&replica.client, &replica.terminal, "opencode");
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, PHONE, rune::Env::new(true, SCALE));
    settle(&mut rt);

    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.connection.layout.is_some());
    assert!(rt.state.phone.as_ref().unwrap().tree.is_some());

    // Set an unrelated wanted pane and disconnect (client == None), then turn lab OFF.
    let unrelated = ResourceId::local(2);
    rt.update(|d, _| {
        d.connection.client = None;
        d.connection.wanted = Some((unrelated.clone(), Instant::now()));
        d.toggle_lab(lab);
    });

    assert!(rt.state.connection.shown.is_none());
    assert!(
        rt.state.connection.layout.is_none(),
        "stale layout containing retired OpenCode pane must be pruned when disconnected"
    );
    assert!(
        rt.state.phone.as_ref().unwrap().tree.is_none(),
        "stale phone.tree containing retired OpenCode pane must be pruned when disconnected"
    );
    assert_eq!(
        rt.state.connection.wanted.as_ref().map(|(id, _)| id),
        Some(&unrelated),
        "unrelated wanted target must be respected, never overwritten with parent fallback"
    );
}

#[test]
fn synchronous_retirement_on_selection_change_and_connection_replacement() {
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "sync-select-secret");
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Sync test draft");
    });

    // Selection change away from OpenCode synchronously revokes front focus
    // and write access (before any poll runs), while keeping the same-source
    // connection warm for instant return until WARM_GRACE expires.
    rt.update(|d, _| d.show(&replica.terminal, "work"));
    assert!(
        rt.state.features.opencode.live.writer(&agent()).is_none(),
        "switching away via show() revokes write access synchronously before poll"
    );
    assert!(
        rt.state.features.opencode.front.is_none(),
        "front clears synchronously on selection change"
    );
    assert!(
        rt.state.features.opencode.live.holds_credential(),
        "same-source connection stays warm inside grace window"
    );
    assert!(
        rt.state.transcript(NATIVE).is_some(),
        "same-connection transcript kept while merely hidden"
    );

    // Returning within WARM_GRACE promotes immediately without re-asking,
    // then replacing connection on Retry drops credential synchronously.
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert!(
        rt.state.features.opencode.live.writer(&agent()).is_some(),
        "returning within WARM_GRACE restores write access without re-asking"
    );
    let other_same = endpoint_server();
    rt.update(|d, _| d.retry_undialed(other_same.client.clone()));
    assert!(
        !rt.state.features.opencode.live.holds_credential(),
        "retry_undialed drops credential synchronously before poll"
    );
    assert!(
        rt.state.features.opencode.sessions.is_empty(),
        "retry_undialed drops transcript synchronously before poll"
    );
    assert_eq!(
        rt.state.features.opencode.compose.draft_for(NATIVE),
        Some("Sync test draft"),
        "same-machine retry keeps draft"
    );

    // Machine switch drops credential, transcript, AND draft synchronously before poll.
    let (replica2, mut rt2) = timeline(true);
    connect_credential(&replica2, &mut rt2, "sync-machine-secret");
    rt2.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Machine A only draft");
    });
    let other_machine = endpoint_server();
    rt2.update(|d, _| d.switch_undialed("other-box", other_machine.client.clone()));
    assert!(
        !rt2.state.features.opencode.live.holds_credential(),
        "switch_undialed drops credential synchronously before poll"
    );
    assert!(
        rt2.state.features.opencode.sessions.is_empty(),
        "switch_undialed drops transcript synchronously before poll"
    );
    assert_eq!(
        rt2.state.features.opencode.compose.draft_for(NATIVE),
        None,
        "switch_undialed drops draft synchronously before poll"
    );
}
