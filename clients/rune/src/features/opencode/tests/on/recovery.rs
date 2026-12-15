//! Prompt failures: what comes back after a refusal, and what a late
//! unconfirmed failure must never do to input typed since.

use opencode_kit::client::Incoming;
use opencode_kit::model::Attachment;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::json;
use session_view::composer::ComposerHost as _;

use super::super::super::compose::Outgoing;
use super::writes::{Lanes, press, prompt_id, refused, writing};
use super::*;

fn draft(rt: &Runtime<Desk>) -> String {
    rt.state.composer_edit().text.clone()
}

/// A prompt carrying `file`, sent from the writable pane.
fn send_with_file(rt: &mut Runtime<Desk>, lanes: &Lanes, words: &str, file: &str) -> String {
    rt.update(|d, tx| {
        assert!(
            d.composer_paste_attachment(Attachment {
                mime: "text/plain".to_owned(),
                name: file.to_owned(),
                bytes: words.as_bytes().to_vec().into(),
                media: None,
            }),
            "the writable pane takes the attachment"
        );
        let edit = d.composer_edit_mut();
        let focused = edit.focused;
        *edit = rune::TextEdit::new(words);
        edit.focused = focused;
        d.composer_send(tx);
    });
    prompt_id(&lanes.taken()[0])
}

fn attached(rt: &Runtime<Desk>) -> Vec<Attachment> {
    rt.state
        .features
        .opencode
        .compose
        .attached
        .files(NATIVE)
        .to_vec()
}

fn failed(error: WireKind) -> WireError {
    WireError {
        method: "POST",
        path: format!("/api/session/{NATIVE}/prompt"),
        kind: error,
    }
}

/// A 5xx is not a refusal: the request may have arrived, so its words and
/// files come back only onto a field nobody has touched, and nothing is
/// sent again on its own.
#[test]
fn an_ambiguous_failure_returns_to_an_empty_field_and_never_replays_it() {
    let (_replica, mut rt, lanes) = writing(false);
    press(&mut rt, "prompt");
    assert!(rt.state.composer_edit().focused);
    let id = send_with_file(&mut rt, &lanes, "maybe sent", "maybe.txt");
    assert_eq!(draft(&rt), "");
    let error = failed(WireKind::Status {
        status: 504,
        tag: None,
        message: None,
    });
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error,
        },
    );
    assert_eq!(draft(&rt), "maybe sent");
    assert!(
        rt.state.composer_edit().focused,
        "the field keeps the keyboard"
    );
    let files = attached(&rt);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "maybe.txt");
    let text = texts(&rt);
    assert!(text.contains("Delivery unconfirmed"), "{text}");
    assert!(!text.contains("Not sent:"), "{text}");
    assert!(lanes.taken().is_empty(), "never replayed on its own");
}

/// The same late failure must never grow a newer draft or attachment set:
/// older words and files stay out of input the person typed since.
#[test]
fn a_late_ambiguous_failure_never_joins_a_newer_draft_or_attachment() {
    let (_replica, mut rt, lanes) = writing(false);
    let id = send_with_file(&mut rt, &lanes, "older attempt", "older.txt");
    rt.update(|d, _| {
        assert!(d.composer_paste_attachment(Attachment {
            mime: "text/plain".to_owned(),
            name: "newer.txt".to_owned(),
            bytes: b"newer bytes".to_vec().into(),
            media: None,
        }));
        *d.composer_edit_mut() = rune::TextEdit::new("newer draft");
    });
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error: failed(WireKind::TimedOut),
        },
    );
    assert_eq!(draft(&rt), "newer draft", "the newer draft is untouched");
    let files = attached(&rt);
    assert_eq!(files.len(), 1, "no older file joins it");
    assert_eq!(files[0].name, "newer.txt");
    let text = texts(&rt);
    assert!(text.contains("Delivery unconfirmed"), "{text}");
    assert!(!text.contains("back in the field"), "{text}");
    assert!(lanes.taken().is_empty(), "never replayed on its own");
}

#[test]
fn a_late_failure_never_replaces_uncommitted_input() {
    let (_replica, mut rt, lanes) = writing(false);
    press(&mut rt, "prompt");
    let id = send_with_file(&mut rt, &lanes, "older attempt", "older.txt");
    rt.update(|d, _| {
        d.composer_edit_mut()
            .ime(&rune::Ime::Preedit("かな".into(), None, Vec::new()));
    });
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error: failed(WireKind::TimedOut),
        },
    );
    let edit = rt.state.composer_edit();
    assert!(edit.text.is_empty(), "no old text in the field");
    assert_eq!(edit.preedit().map(|(marked, _)| marked), Some("かな"));
    assert!(attached(&rt).is_empty(), "no old files in the draft");
    assert!(lanes.taken().is_empty(), "nothing is replayed");
}

/// A certain refusal never lands on a newer draft either, and its copy
/// never claims words came back when they didn't.
#[test]
fn a_refused_prompt_never_joins_a_newer_draft_or_attachment() {
    let (_replica, mut rt, lanes) = writing(false);
    let id = send_with_file(&mut rt, &lanes, "older attempt", "older.txt");
    rt.update(|d, _| {
        assert!(d.composer_paste_attachment(Attachment {
            mime: "text/plain".to_owned(),
            name: "newer.txt".to_owned(),
            bytes: b"newer bytes".to_vec().into(),
            media: None,
        }));
        *d.composer_edit_mut() = rune::TextEdit::new("newer draft");
    });
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error: refused(400, &format!("/api/session/{NATIVE}/prompt")),
        },
    );
    assert_eq!(draft(&rt), "newer draft", "the newer draft is untouched");
    let files = attached(&rt);
    assert_eq!(files.len(), 1, "no older file joins it");
    assert_eq!(files[0].name, "newer.txt");
    let text = texts(&rt);
    assert!(text.contains("Not sent:"), "{text}");
    assert!(!text.contains("back in the field"), "{text}");
    assert!(lanes.taken().is_empty(), "nothing is replayed");
}

/// A late failure for a prompt OpenCode already confirmed never undoes the
/// queue, or a delivered prompt, and never refills the field.
#[test]
fn a_late_failure_never_undoes_a_confirmed_queue_or_delivery() {
    for delivered in [false, true] {
        let (_replica, mut rt, lanes) = writing(true);
        rt.update(|d, tx| {
            *d.composer_edit_mut() = rune::TextEdit::new("next, the docks");
            d.composer_send(tx);
        });
        let id = prompt_id(&lanes.taken()[0]);
        lanes.event(
            &mut rt,
            "session.inbox.enqueued",
            json!({ "sessionID": NATIVE, "inboxID": id }),
        );
        if delivered {
            lanes.event(
                &mut rt,
                "session.inbox.delivered",
                json!({ "sessionID": NATIVE, "inboxID": id }),
            );
        }
        lanes.say(
            &mut rt,
            Incoming::SendFailed {
                session: NATIVE.to_owned(),
                id,
                error: refused(400, &format!("/api/session/{NATIVE}/prompt")),
            },
        );
        let compose = &rt.state.features.opencode.compose;
        assert_eq!(draft(&rt), "", "delivered={delivered}");
        assert!(!texts(&rt).contains("Not sent:"), "delivered={delivered}");
        assert!(
            !texts(&rt).contains("Delivery unconfirmed"),
            "delivered={delivered}"
        );
        if delivered {
            assert!(compose.outgoing.is_empty(), "delivered={delivered}");
            assert!(!texts(&rt).contains("Queued"), "delivered={delivered}");
        } else {
            assert!(
                matches!(compose.outgoing.get(NATIVE), Some(Outgoing::Queued { .. })),
                "the confirmed queue stands, delivered={delivered}"
            );
            assert!(texts(&rt).contains("Queued"), "{}", texts(&rt));
        }
        assert!(lanes.taken().is_empty(), "nothing is replayed");
    }
}

#[test]
fn an_endpoint_recheck_replacement_recovers_only_unconfirmed_input() {
    for confirmed in [false, true] {
        let (_replica, mut rt, old) = writing(false);
        let id = send_with_file(&mut rt, &old, "Check before sending again", "notes.txt");
        if confirmed {
            old.event(
                &mut rt,
                "session.inbox.enqueued",
                json!({ "sessionID": NATIVE, "inboxID": id }),
            );
        }

        let (replacement, _) = rt
            .state
            .features
            .opencode
            .live
            .plug(&agent(), "http://127.0.0.1:9");
        settle(&mut rt);
        let compose = &rt.state.features.opencode.compose;
        assert!(!compose.sending(NATIVE));
        assert_eq!(compose.unconfirmed(NATIVE), !confirmed);
        assert_eq!(
            compose.draft_for(NATIVE),
            Some(if confirmed {
                ""
            } else {
                "Check before sending again"
            })
        );
        assert_eq!(attached(&rt).len(), usize::from(!confirmed));
        assert_eq!(
            matches!(compose.outgoing.get(NATIVE), Some(Outgoing::Queued { .. })),
            confirmed
        );
        assert!(
            replacement.try_recv().is_err(),
            "never replay automatically"
        );
    }
}

#[test]
fn an_endpoint_replacement_preserves_a_newer_draft_and_file() {
    let (_, mut rt, old) = writing(false);
    send_with_file(&mut rt, &old, "Older attempt", "older.txt");
    rt.update(|d, _| {
        assert!(d.composer_paste_attachment(Attachment {
            mime: "text/plain".to_owned(),
            name: "newer.txt".to_owned(),
            bytes: b"newer".to_vec().into(),
            media: None,
        }));
        *d.composer_edit_mut() = rune::TextEdit::new("Newer draft");
    });
    let (new, _) = rt
        .state
        .features
        .opencode
        .live
        .plug(&agent(), "http://127.0.0.1:9");
    settle(&mut rt);
    assert_eq!(draft(&rt), "Newer draft");
    assert_eq!(
        attached(&rt)
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>(),
        ["newer.txt"]
    );
    assert!(rt.state.features.opencode.compose.unconfirmed(NATIVE));
    assert!(new.try_recv().is_err());
}

#[test]
fn a_receipt_already_queued_wins_over_an_endpoint_refusal_in_the_same_poll() {
    use phux_client_runtime::control::EndpointError;
    use std::time::{Duration, Instant};

    let (_, mut rt, old) = writing(false);
    let id = send_with_file(&mut rt, &old, "Already accepted", "notes.txt");
    old.say(
        &mut rt,
        Incoming::StreamDown(WireError::new("GET", "/api/event", WireKind::TimedOut)),
    );
    let live = &mut rt.state.features.opencode.live;
    let (_, ask) = live
        .due(Instant::now() + Duration::from_secs(5))
        .pop()
        .unwrap();
    old.enqueue(Incoming::PromptAccepted {
        session: NATIVE.to_owned(),
        id,
    });
    live.answerer(agent(), ask)(Err(EndpointError::Unsupported));
    settle(&mut rt);
    let compose = &rt.state.features.opencode.compose;
    assert!(!compose.sending(NATIVE));
    assert!(
        !compose.unconfirmed(NATIVE),
        "already confirmed, not uncertain"
    );
    assert_eq!(compose.draft_for(NATIVE), Some(""));
}

#[test]
fn stale_receipts_do_not_unlock_the_current_stop_or_answer() {
    use session_view::dock::DockHost as _;

    let (_, mut rt, lanes) = writing(false);
    lanes.event(
        &mut rt,
        "permission.asked",
        json!({
            "id": "perm_1", "sessionID": NATIVE,
            "action": "read", "resources": ["notes.txt"], "message": "Read notes.txt",
        }),
    );
    rt.update(|d, tx| {
        d.composer_stop(tx);
        d.dock_reply_permission("perm_1", "once");
    });
    assert_eq!(lanes.taken().len(), 2);
    let oc = &mut rt.state.features.opencode;
    let current = oc.live.conn_generation(&agent()).unwrap();
    let stop = Incoming::InterruptAcknowledged {
        session: NATIVE.to_owned(),
        attempt: 0,
        interrupted: true,
    };
    let refused = Incoming::Failed(refused(
        404,
        &format!("/api/session/{NATIVE}/permission/perm_1/reply"),
    ));
    for event in [&stop, &refused] {
        assert!(!oc.compose.hear(event, current + 1, |_| false));
    }
    assert!(oc.compose.stopping(NATIVE));
    assert!(rt.state.dock_busy("perm_1"));
    let oc = &mut rt.state.features.opencode;
    assert!(oc.compose.hear(&stop, current, |_| false));
    assert!(oc.compose.hear(&refused, current, |_| false));
    assert!(!oc.compose.stopping(NATIVE));
    assert!(!rt.state.dock_busy("perm_1"));
}

#[test]
fn request_replied_settles_permission_without_sse_confirmation() {
    use session_view::dock::DockHost as _;

    let (_, mut rt, lanes) = writing(false);
    lanes.event(
        &mut rt,
        "permission.asked",
        json!({
            "id": "perm_http_only", "sessionID": NATIVE,
            "action": "read", "resources": ["notes.txt"], "message": "Read notes.txt",
        }),
    );
    rt.update(|d, _| d.dock_reply_permission("perm_http_only", "once"));
    assert_eq!(lanes.taken().len(), 1);
    assert!(rt.state.dock_busy("perm_http_only"));
    // HTTP reply succeeds even if SSE permission.replied is missed.
    lanes.say(
        &mut rt,
        Incoming::RequestReplied("perm_http_only".to_owned()),
    );
    assert!(!rt.state.dock_busy("perm_http_only"));
    assert!(rt.state.dock_pending(NATIVE).is_empty());
}

#[test]
fn navigating_away_drains_already_queued_prompt_acceptance_before_dropping_conn() {
    let (replica, mut rt, lanes) = writing(false);
    let id = send_with_file(&mut rt, &lanes, "Confirmed before switch", "notes.txt");
    lanes.enqueue(Incoming::PromptAccepted {
        session: NATIVE.to_owned(),
        id,
    });
    // Navigate away immediately without an intermediate poll.
    rt.update(|d, _| d.show(&replica.terminal, "work"));
    settle(&mut rt);
    let compose = &rt.state.features.opencode.compose;
    assert!(!compose.sending(NATIVE));
    assert!(
        !compose.unconfirmed(NATIVE),
        "already-queued acceptance receipt must not become unconfirmed on switch"
    );
    assert_eq!(compose.draft_for(NATIVE), Some(""));
    assert!(attached(&rt).is_empty());
}

#[test]
fn desktop_composer_ignores_duplicate_send_while_in_flight() {
    let (_, mut rt, lanes) = writing(false);
    rt.update(|d, tx| {
        *d.composer_edit_mut() = rune::TextEdit::new("First prompt");
        d.composer_send(tx);
        *d.composer_edit_mut() = rune::TextEdit::new("Second while sending");
        d.composer_send(tx);
    });
    assert_eq!(
        lanes.taken().len(),
        1,
        "second send ignored while in flight"
    );
    assert_eq!(draft(&rt), "Second while sending");
}

#[test]
fn duplicate_permission_reply_is_ignored_while_in_flight() {
    use session_view::dock::DockHost as _;

    let (_, mut rt, lanes) = writing(false);
    lanes.event(
        &mut rt,
        "permission.asked",
        json!({
            "id": "perm_once_only", "sessionID": NATIVE,
            "action": "read", "resources": ["notes.txt"], "message": "Read notes.txt",
        }),
    );
    rt.update(|d, _| {
        d.dock_reply_permission("perm_once_only", "once");
        d.dock_reply_permission("perm_once_only", "once");
    });
    assert_eq!(
        lanes.taken().len(),
        1,
        "duplicate permission reply before redraw must not send twice"
    );
}

#[test]
fn rechecking_shows_inert_reconnecting_dock_without_admitting_writes() {
    use std::time::{Duration, Instant};

    let (_, mut rt, lanes) = writing(false);
    lanes.say(
        &mut rt,
        Incoming::StreamDown(WireError::new("GET", "/api/event", WireKind::TimedOut)),
    );
    rt.update(|d, _| {
        let _ = d
            .features
            .opencode
            .live
            .due(Instant::now() + Duration::from_secs(5));
    });
    settle(&mut rt);
    assert!(
        !crate::features::opencode::compose::writable(&rt.state, &agent()),
        "rechecking must not admit writes"
    );
    assert!(
        rt.find("opencode-reconnecting-dock").is_some(),
        "inert reconnecting dock keeps layout geometry stable while rechecking"
    );
    assert!(rt.find("prompt").is_none());
}
