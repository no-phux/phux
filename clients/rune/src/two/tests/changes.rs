//! Making and closing sessions, tabs and blocks from the Sessions page.

use phux_client::blocks::{Became, Once};
use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, CloseTarget, Op};
use phux_core::{OperationId, SessionKey};
use phux_protocol::v2 as wire;

use super::{BUILD, Phone};
use crate::desk::Desk;
use crate::test_support::notice;

impl Phone {
    /// On its shell with the Sessions page open.
    fn on_sessions() -> Self {
        let mut phone = Self::showing(BUILD);
        phone.does(Desk::open_phone_sessions);
        drop(phone.scene.asked());
        phone
    }

    /// The one change that was asked for.
    fn change(&self) -> (wire::OperationId, Op) {
        let (once, _) = self.scene.asked();
        let changes = once.into_iter().filter_map(|(operation, once)| match once {
            Once::Change(request) => Some((operation, Request::op(&request).clone())),
            _ => None,
        });
        let [change] = changes.collect::<Vec<_>>().try_into().unwrap();
        change
    }

    fn is_done(&mut self, operation: wire::OperationId, applied: wire::Applied) {
        let applied = Some(Box::new(applied));
        self.scene.became(operation, Became::Done(applied));
        self.turn();
        self.turn();
    }

    fn shown(&self) -> (Option<SessionKey>, Option<BlockKey>) {
        let two = self.rt.state.two().unwrap();
        (two.session(), two.pane.as_ref().map(|pane| pane.block))
    }
}

fn applied(operation: wire::OperationId) -> wire::Applied {
    wire::Applied {
        operation,
        again: false,
        blocks: Vec::new(),
        tabs: Vec::new(),
        session: None,
        views: Vec::new(),
        closing: None,
        is_close: None,
        extra: wire::Extra::default(),
    }
}

fn made(operation: wire::OperationId, session: SessionKey) -> wire::Applied {
    wire::Applied {
        session: Some(wire::SessionKey::from_bytes(*session.as_bytes())),
        ..applied(operation)
    }
}

#[test]
fn a_new_session_is_gone_to_once_it_is_in_the_list() {
    let mut phone = Phone::on_sessions();
    phone.picture("sessions-with-new");
    phone.tap("phone-session-new");
    let (operation, op) = phone.change();
    assert!(
        matches!(op, Op::SessionCreate { name, tabs, .. } if name == "phone" && tabs.len() == 1)
    );
    phone.tap("phone-session-new");
    assert!(phone.scene.asked().0.is_empty(), "one at a time");

    let before = phone.shown();
    let (late, shell) = phone.scene.makes("phone");
    phone.is_done(operation, made(operation, late));
    assert_eq!(phone.shown(), before, "the list does not have it yet");

    phone.scene.tell();
    phone.turn();
    phone.turn();
    assert_eq!(phone.shown(), (Some(late), Some(shell)));
    assert!(phone.rt.state.phone_page().is_none());
}

#[test]
fn who_goes_elsewhere_meanwhile_stays_there() {
    let mut phone = Phone::on_sessions();
    phone.tap("phone-session-new");
    let (operation, _) = phone.change();
    let (work, board) = (phone.scene.work, phone.scene.board);
    phone.does(|desk| desk.open_block_of_two(work, board));
    let (late, _) = phone.scene.makes("phone");
    phone.scene.tell();
    phone.is_done(operation, made(operation, late));
    assert_eq!(phone.shown(), (Some(work), Some(board)));
}

#[test]
fn a_session_that_is_not_made_says_why() {
    let mut phone = Phone::on_sessions();
    phone.tap("phone-session-new");
    let (operation, _) = phone.change();
    let no = Became::NotSent("this device may only look".to_owned());
    phone.scene.became(operation, no);
    phone.turn();
    let said = notice(&phone.rt.state);
    assert_eq!(said, "Not opened: this device may only look");
    phone.tap("phone-session-new");
    phone.change();
}

#[test]
fn a_new_tab_is_asked_for_in_its_session() {
    let mut phone = Phone::on_sessions();
    let work = phone.scene.work;
    phone.tap(&format!("phone-two-add-{work}"));
    let (_, op) = phone.change();
    assert!(matches!(op, Op::TabOpen { session, .. } if session == work));
}

#[test]
fn what_is_closed_from_its_menu_can_be_taken_back() {
    let mut phone = Phone::on_sessions();
    let work = phone.scene.work;
    phone.tap(&format!("phone-two-more-{work}"));
    phone.picture("session-menu");
    phone.tap("phone-menu-Close");
    let (operation, op) = phone.change();
    let Op::Close {
        target,
        undo_for_ms,
        ..
    } = op
    else {
        panic!("{op:?}");
    };
    assert_eq!((target, undo_for_ms), (CloseTarget::Session(work), 10_000));

    let closing = wire::Closing {
        close: wire::OperationId::from_bytes([5; 16]),
        until: wire::Stamp(1),
    };
    let done = wire::Applied {
        closing: Some(closing.into()),
        ..applied(operation)
    };
    phone.is_done(operation, done);
    assert_eq!(notice(&phone.rt.state), "Closed release");
    phone.picture("closed-with-undo");
    let toast = phone.rt.state.toasts().front().unwrap().id;
    phone.does(|desk| desk.take_offer_of(toast));
    let (_, op) = phone.change();
    let close = Some(OperationId::from_bytes([5; 16]));
    assert_eq!(op, Op::UndoClose { close });
}
