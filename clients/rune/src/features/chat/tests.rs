//! Transcript records → rows → the phone's conversation and its switch.

use std::sync::Arc;

use phux_client_core::session::AgentStreamInfo;
use phux_client_core::session::agent_stream::{AgentEventKind, AgentEventRecord};
use phux_client_core::session::agent_transcript::{
    ToolStatus, TranscriptEntry, TranscriptRole, TranscriptTool,
};
use phux_client_runtime::control::{AgentPublication, AgentRecordMode, AgentSessionInfo, Event};
use phux_protocol::ids::ResourceId;
use phux_protocol::{BootstrapId, StreamId};
use rune::{Runtime, TouchPhase};

use super::Chat;
use crate::conversation::{Row, rows};
use crate::desk::Desk;
use crate::test_support::drive::{press, settle};

fn entry(id: &str, role: TranscriptRole, text: &str) -> TranscriptEntry {
    TranscriptEntry {
        id: id.to_owned(),
        role,
        text: text.to_owned(),
        truncated: false,
        is_final: true,
        tool: None,
    }
}

fn tool(id: &str, name: &str, summary: &str, status: ToolStatus) -> TranscriptEntry {
    TranscriptEntry {
        tool: Some(TranscriptTool {
            name: name.to_owned(),
            call_id: id.to_owned(),
            summary: summary.to_owned(),
            status,
            output: String::new(),
        }),
        ..entry(id, TranscriptRole::Tool, "")
    }
}

/// One turn: the prompt, two tool calls, the reply.
fn turn() -> Vec<TranscriptEntry> {
    vec![
        entry("u1", TranscriptRole::User, "Fix the flaky login test"),
        entry("th", TranscriptRole::Thinking, "hmm"),
        tool("t1", "Read", "tests/login.rs", ToolStatus::Ok),
        tool("t2", "Bash", "cargo test login", ToolStatus::Error),
        entry(
            "a1",
            TranscriptRole::Assistant,
            "The test raced the clock; it waits on the session now.",
        ),
    ]
}

/// The agent session `100` under `parent`, publishing `entries`.
fn published(parent: &ResourceId, mode: AgentRecordMode, entries: &[TranscriptEntry]) -> Event {
    let records = (1..)
        .zip(entries)
        .map(|(seq, entry)| AgentEventRecord {
            seq,
            ts_ms: seq,
            kind: AgentEventKind::ProviderRaw,
            data: entry.clone().into_data("claude"),
        })
        // A lifecycle record that carries no entry passes by.
        .chain([AgentEventRecord {
            seq: 99,
            ts_ms: 99,
            kind: AgentEventKind::Stop,
            data: serde_json::json!({}),
        }])
        .collect();
    Event::AgentPublication {
        publication: Arc::new(AgentPublication {
            resource_id: ResourceId::local(100),
            stream: AgentStreamInfo {
                stream_id: StreamId::new(1).unwrap(),
                bootstrap_id: BootstrapId::new(1).unwrap(),
                last_seq: 99,
            },
            mode,
            records,
        }),
        session: AgentSessionInfo {
            parent: Some(parent.clone()),
            provider: Some("claude".to_owned()),
            native_id: None,
        },
    }
}

#[test]
fn rows_fold_each_tool_run_and_leave_reasoning_out() {
    let entries = turn();
    let folded = rows(&entries);
    assert_eq!(folded.len(), 3, "{folded:?}");
    assert_eq!(folded[0], Row::User("Fix the flaky login test"));
    let Row::Worked(steps) = &folded[1] else {
        panic!("a fold: {folded:?}");
    };
    assert_eq!(
        steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["t1", "t2"]
    );
    assert!(matches!(folded[2], Row::Assistant(words) if words.starts_with("The test raced")));
    // A reply between two runs splits them.
    let mut split = turn();
    split.push(tool("t3", "Edit", "src/login.rs", ToolStatus::Ok));
    assert!(matches!(rows(&split).last(), Some(Row::Worked(steps)) if steps.len() == 1));
}

#[test]
fn a_repeated_id_replaces_and_a_replacement_starts_over() {
    let terminal = ResourceId::local(1);
    let mut chat = Chat::default();
    assert!(chat.apply(0, &published(&terminal, AgentRecordMode::Append, &turn())));
    let mut partial = entry("a1", TranscriptRole::Assistant, "Done.");
    partial.is_final = false;
    assert!(chat.apply(
        0,
        &published(&terminal, AgentRecordMode::Append, &[partial])
    ));
    let log = chat.log(&terminal).unwrap();
    assert_eq!(log.len(), 5, "replaced in place, not appended");
    assert_eq!(log[4].text, "Done.");
    // Nothing that carries no entry draws anything.
    assert!(!chat.apply(0, &published(&terminal, AgentRecordMode::Append, &[])));
    let fresh = [entry("u9", TranscriptRole::User, "again")];
    assert!(chat.apply(0, &published(&terminal, AgentRecordMode::Replace, &fresh)));
    assert_eq!(chat.log(&terminal).unwrap().len(), 1);
    assert!(
        chat.log(&ResourceId::local(2)).is_none(),
        "another terminal's"
    );
    // A successor connection keeps nothing of its predecessor's.
    assert!(!chat.apply(1, &Event::TopologyChanged));
    assert!(chat.log(&terminal).is_none());
}

/// The phone over the scene's agent terminal, which has published `turn`
/// when `transcript`, and asks a question when `asking`.
fn phone(transcript: bool, asking: bool) -> (Runtime<Desk>, ResourceId) {
    let scene = crate::test_support::scene::Scene::new(str::to_owned, false);
    let terminal = scene.replica.terminal.clone();
    let mut rt = scene.window(true);
    let id = terminal.clone();
    rt.update(move |d, _| {
        if transcript {
            crate::features::event(d, &published(&id, AgentRecordMode::Replace, &turn()));
        }
        if asking {
            d.activities.apply(
                &Event::AgentAsked {
                    terminal_id: id,
                    question_id: "q1".into(),
                    text: "Commit the fix?".into(),
                    suggestions: vec!["Commit".into(), "Not yet".into()],
                    waiting_seconds: None,
                    resource: None,
                },
                &[],
            );
        }
    });
    settle(&mut rt);
    (rt, terminal)
}

fn says(rt: &Runtime<Desk>, words: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)))
}

#[test]
fn a_pane_without_a_transcript_offers_no_switch() {
    let (rt, terminal) = phone(false, false);
    assert!(rt.find("chat-show-chat").is_none());
    assert!(rt.find(&format!("chat-{terminal}")).is_none());
}

#[test]
fn the_phone_flips_an_agent_between_its_terminal_and_the_conversation() {
    let (mut rt, terminal) = phone(true, true);
    let chat = format!("chat-{terminal}");
    // Terminal is the default.
    assert!(rt.find(&chat).is_none());
    assert!(rt.find("chat-show-chat").is_some());

    press(&mut rt, "chat-show-chat", TouchPhase::Ended);
    settle(&mut rt);
    assert!(rt.find(&chat).is_some(), "the conversation");
    assert!(says(&rt, "Fix the flaky login test"));
    assert!(says(&rt, "The test raced the clock"));
    assert!(says(&rt, "Worked · 2 steps"));
    assert!(!says(&rt, "cargo test login"), "the fold starts closed");
    assert!(!says(&rt, "hmm"), "reasoning stays out");
    // The question reads after the conversation, in its own card.
    let card = format!("ask-{terminal}");
    let (ask, talk) = (
        rt.presented(&card).unwrap().0,
        rt.presented(&chat).unwrap().0,
    );
    assert!(
        ask[1] >= talk[1] + talk[3] - 0.5,
        "card {ask:?} under {talk:?}"
    );

    press(&mut rt, "chat-worked-t1", TouchPhase::Ended);
    settle(&mut rt);
    assert!(says(&rt, "Bash cargo test login"));
    assert!(says(&rt, "Read tests/login.rs"));

    press(&mut rt, "chat-show-terminal", TouchPhase::Ended);
    settle(&mut rt);
    assert!(rt.find(&chat).is_none(), "back to the live terminal");
    let ask = rt.presented(&card).unwrap().0;
    let screen = rt
        .presented(&crate::ui::element_keys::pane_card(&terminal))
        .unwrap()
        .0;
    assert!(ask[1] < screen[1], "the card above the terminal again");
}

/// The conversation with its fold open and the question under it.
#[test]
fn phone_chat_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let (mut rt, _) = phone(true, true);
    press(&mut rt, "chat-show-chat", TouchPhase::Ended);
    press(&mut rt, "chat-worked-t1", TouchPhase::Ended);
    settle(&mut rt);
    crate::test_support::server::paint(
        gpu,
        &mut rt,
        crate::test_support::PHONE,
        crate::test_support::SCALE,
        "chat",
        "phone-chat",
    );
}
