//! An agent's session, read as a conversation.

use phux_client_core::session::agent_transcript::{TranscriptEntry, TranscriptRole};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::agent::{About, Page, READ, RECORDED, RECORDS, Read};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::EventSent;
use serde_json::Value;

use super::{BUILD, Phone};
use crate::server::{block_key, scene::HOST};

/// A record as the server keeps it.
fn record(seq: u64, role: TranscriptRole, text: &str) -> Value {
    let entry = TranscriptEntry {
        id: format!("entry-{seq}"),
        role,
        text: text.to_owned(),
        truncated: false,
        is_final: true,
        tool: None,
    };
    let data = entry.into_data("claude");
    serde_json::json!({ "seq": seq, "ts_ms": seq, "type": "provider_raw", "data": data })
}

impl Phone {
    /// What was asked for of the session since: the numbers and what of it.
    fn reads_of_chat(&self) -> Vec<(u32, Read)> {
        let (_, said) = self.scene.asked();
        let reads = said.into_iter().filter_map(|message| match message {
            FromClient::BlockRead(read) if read.method == READ => Some((
                read.request_id,
                serde_json::from_slice(&read.args.bytes).unwrap(),
            )),
            _ => None,
        });
        reads.collect()
    }

    fn page(&mut self, asked: u32, before: u64, records: Vec<Value>) {
        let page = Page {
            about: About {
                provider: "claude".to_owned(),
                native_id: None,
                fresh: None,
                pid: None,
            },
            before,
            records,
            more: false,
        };
        self.scene.answers(asked, &page);
        self.turn();
    }

    fn records(&mut self, session: BlockKey, record: &Value) {
        let change = wire::Change::Custom {
            block: block_key(session),
            name: RECORDED.to_owned(),
        };
        self.scene.hears(EventSent {
            host: wire::HostKey::from_bytes(*HOST.as_bytes()),
            session: None,
            view: None,
            live: None,
            event: Box::new(wire::Event {
                change: change.into(),
                extra: wire::Extra::new(),
            }),
            body: Some(wire::Opaque::new(RECORDS, record.to_string())),
            more: None,
            operation: None,
        });
        self.turn();
    }

    fn entries(&self) -> Vec<&str> {
        let chat = self.rt.state.server().unwrap().chat().unwrap_or_default();
        chat.iter().map(|entry| entry.text.as_str()).collect()
    }
}

#[test]
fn an_agent_is_read_as_a_conversation() {
    let mut phone = Phone::showing(BUILD);
    let shell = phone.scene.shell;
    assert!(phone.reads_of_chat().is_empty(), "no agent runs there");
    let session = phone.scene.talks(shell);
    phone.turn();
    let [(asked, read)] = phone.reads_of_chat().try_into().unwrap();
    assert!(read.after.is_none() && read.tail.is_some());
    assert!(!phone.has("chat-show-chat"), "nothing was said yet");
    let said = vec![
        record(1, TranscriptRole::User, "Fix the login test"),
        record(2, TranscriptRole::Assistant, "It raced the clock."),
    ];
    phone.page(asked, 0, said);
    assert!(!phone.has("chat-reply"), "its terminal stays until asked");
    phone.tap("chat-show-chat");
    phone.records(session, &record(3, TranscriptRole::User, "Ship it"));
    assert_eq!(
        phone.entries(),
        ["Fix the login test", "It raced the clock.", "Ship it"]
    );
    phone.picture("chat");

    // One that does not follow on: what is between is read.
    phone.records(session, &record(6, TranscriptRole::Assistant, "Done."));
    let [(asked, read)] = phone.reads_of_chat().try_into().unwrap();
    assert_eq!(read.after, Some(3));
    let missed = (4..=6).map(|seq| record(seq, TranscriptRole::Assistant, "Done."));
    phone.page(asked, 3, missed.collect());
    assert_eq!(phone.entries().len(), 6);
    assert!(phone.reads_of_chat().is_empty());

    phone.tap("chat-show-terminal");
    assert!(phone.has("phone-two-stage"));
}

#[test]
fn a_conversation_that_may_not_be_read_is_not_offered() {
    let mut phone = Phone::showing(BUILD);
    let shell = phone.scene.shell;
    phone.scene.talks(shell);
    phone.turn();
    let [(asked, _)] = phone.reads_of_chat().try_into().unwrap();
    phone.scene.refuses(asked, "this device may not");
    phone.turn();
    assert!(!phone.has("chat-show-chat"));
    assert!(phone.rt.state.notice.is_none(), "nobody asked by hand");
}
