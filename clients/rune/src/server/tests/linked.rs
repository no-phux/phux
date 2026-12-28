//! Computers that the paired one has linked.

use phux_client::blocks::{Became, State};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{AWAY, COMPUTERS};

use super::{BUILD, Live, Phone, choice, type_words};
use crate::desk::Desk;
use crate::desk::phone::server::OnPhone;
use crate::server::scene::Scene;
use crate::test_support::notice;

impl Phone {
    /// The calls and reads that went to its computer, by their numbers.
    fn calls(&self, method: &str) -> Vec<u32> {
        let (_, said) = self.scene.asked();
        let calls = said.into_iter().filter_map(|message| match message {
            FromClient::BlockCall(call) if call.method == method => Some(call.request_id),
            FromClient::BlockRead(read) if read.method == method => Some(read.request_id),
            _ => None,
        });
        calls.collect()
    }

    /// Goes to the computer "mini", which the paired one has linked.
    pub(super) fn goes_behind(&mut self) -> Scene {
        let (mut server, mut scene) = Scene::new();
        "mini".clone_into(&mut server.name);
        self.does(|desk| desk.put_before(OnPhone::new(server)));
        scene.comes();
        self.turn();
        self.turn();
        scene.shows(BUILD, None);
        self.turn();
        scene
    }

    fn on(&self) -> &str {
        &self.rt.state.server().unwrap().name
    }
}

#[test]
fn the_list_of_sessions_has_the_linked_computers_when_somebody_looks() {
    let mut phone = Phone::showing(BUILD);
    assert!(phone.calls(COMPUTERS).is_empty(), "nobody looks");
    phone.does(Desk::open_phone_sessions);
    let [asked] = phone.calls(COMPUTERS).try_into().unwrap();
    phone.scene.has_linked(asked);
    phone.turn();
    phone.picture("linked");
    let work = phone.scene.work;
    assert!(phone.has("phone-two-linked-mini") && phone.has("phone-two-linked-rack"));
    assert!(phone.has(&format!("phone-two-linked-mini-{work}")));
}

#[test]
fn a_linked_computer_has_the_screen_and_the_paired_one_stays() {
    let mut phone = Phone::showing(BUILD);
    let shown = phone.shown();
    phone.scene.asks(choice(false));
    let mini = phone.goes_behind();
    assert_eq!(phone.on(), "mini");
    type_words(&mut phone, "l");
    assert!(mini.asked().0.len() == 1 && phone.scene.asked().0.is_empty());
    phone.does(Desk::open_phone_sessions);
    assert!(
        phone.calls(COMPUTERS).is_empty(),
        "one way leads no further"
    );
    phone.picture("linked-back");
    phone.tap("phone-two-back");
    assert_eq!((phone.on(), phone.shown()), ("studio", shown));
}

#[test]
fn what_became_of_typing_is_said_with_its_computer() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    type_words(&mut phone, "l");
    let (operation, _) = phone.scene.asked().0.remove(0);
    let _mini = phone.goes_behind();
    phone
        .scene
        .became(operation, Became::NotTaken("it ended".to_owned()));
    phone.turn();
    assert_eq!(notice(&phone.rt.state), "Not typed on studio: it ended");
}

/// The paired one tells the phone what waits, and is the one to pair with.
#[test]
fn a_linked_computer_that_refuses_is_not_paired_again() {
    let mut phone = Phone::showing(BUILD);
    let (server, mini) = Scene::new();
    phone.does(|desk| desk.put_before(OnPhone::new(server)));
    phone.rt.update(|desk, _| {
        let mut native = crate::mobile::Platform::test();
        let gateway = "https://live.example/live".to_owned();
        let live = Live::new("phone-1".to_owned(), gateway, "0123".to_owned());
        native.live = Some(live);
        desk.native = Some(native);
        drop(desk.take_presence());
    });
    assert_eq!(phone.calls(AWAY).len(), 1);
    mini.goes(State::Refused("no computer mini".to_owned()));
    phone.turn();
    assert!(phone.has("phone-two-look") && !phone.has("phone-two-pair"));
}
