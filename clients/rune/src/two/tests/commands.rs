//! The command menu.

use std::sync::Arc;

use phux_client::blocks::Tries;
use phux_client::blocks::forward::Ports;
use phux_client_runtime::Target;
use phux_client_runtime::local_forward::Port;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::terminal::PORTS;

use super::{BUILD, Phone};
use crate::mobile::Platform;

/// What a block says that two programs listen in.
const LISTENS: &str = r#"{"ports":[
    {"port":5173,"address":"127.0.0.1","family":"ipv4","pid":7},
    {"port":44001,"address":"127.0.0.1","family":"ipv4","pid":8}]}"#;

impl Phone {
    /// The menu, with these words in its field.
    fn menu(&mut self, words: &str) -> Vec<String> {
        if !self.rt.state.palette_open {
            if !self.has("phone-command") {
                self.tap("phone-two-stage");
            }
            self.tap("phone-command");
        }
        words.clone_into(&mut self.rt.state.palette_query.text);
        self.rt.update(|desk, _| desk.palette_edited());
        self.turn();
        let hits = self.rt.state.palette_hits();
        hits.into_iter().map(|hit| hit.item.title).collect()
    }

    /// Run the best row for these words.
    pub(super) fn runs(&mut self, words: &str) {
        self.menu(words);
        self.tap("palette-row-0");
        assert!(!self.rt.state.palette_open, "{words}");
    }

    fn title(&self) -> String {
        self.rt.state.two().unwrap().title().unwrap()
    }
}

#[test]
fn the_menu_has_the_commands_the_blocks_and_the_sessions() {
    let mut phone = Phone::showing(BUILD);
    let all = phone.menu("");
    assert_eq!(all[..3], ["New tab", "Paste", "Find in terminal"]);
    for row in [
        "Release review",
        "Sprint 12",
        "notes",
        "Close tab",
        "Theme: System",
    ] {
        assert!(all.iter().any(|title| title == row), "{row}: {all:?}");
    }
    // Nothing that would do nothing here.
    for row in ["Split on another host…", "Lock tab"] {
        assert!(!all.iter().any(|title| title == row), "{row}");
    }
    phone.picture("commands");
    phone.runs("Release review");
    assert_eq!(phone.title(), "Release review");
}

#[test]
fn commands_reach_the_computer() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    phone.runs("New tab");
    assert_eq!(phone.scene.asked().0.len(), 1);
    phone.runs("Next tab");
    assert_eq!(phone.title(), "Sprint 12");
    phone.runs("Close tab");
    assert_eq!(phone.scene.asked().0.len(), 1);
    // What is found nowhere can be made or run.
    let rows = phone.menu("make watch");
    assert_eq!(rows.len(), 2, "{rows:?}");
    phone.tap("palette-row-1");
    assert_eq!(phone.scene.asked().0.len(), 1);
}

#[test]
fn a_page_of_a_program_opens_from_the_menu_and_its_port_ends_there() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    phone.menu("");
    let (_, said) = phone.scene.asked();
    let asked: Vec<_> = said
        .iter()
        .filter_map(|message| match message {
            FromClient::BlockRead(read) if read.method == PORTS => Some(read.request_id),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 3, "each block of the session");
    let listens: serde_json::Value = serde_json::from_str(LISTENS).unwrap();
    phone.scene.answers(asked[0], &listens);
    phone.scene.refuses(asked[1], "no such method");
    phone.turn();
    let rows = phone.menu("localhost");
    assert_eq!(rows, ["Open localhost:5173"], "none for programs alone");

    phone.rt.update(|desk, _| {
        desk.native = Some(Platform::test());
        let nowhere = Target::ws("ws://127.0.0.1:1");
        let on = desk.phone.as_mut().unwrap().two_mut().unwrap();
        on.ports = Ports::new(nowhere, "phone", Tries::default(), Arc::new(|| {})).ok();
        on.ports.as_ref().unwrap().open(5173, Port::Prefer).unwrap();
    });
    phone.runs("Open localhost");
    let urls = |phone: &mut Phone| {
        let native = phone.rt.state.native.as_mut().unwrap();
        std::mem::take(&mut native.in_app_urls)
    };
    assert_eq!(urls(&mut phone).len(), 1);
    phone.runs("Forwarding localhost");
    let on = phone.rt.state.on_two().unwrap();
    assert!(on.ports.as_ref().unwrap().list().is_empty());
}
