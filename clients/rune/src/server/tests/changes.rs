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
    pub(super) fn change(&self) -> (wire::OperationId, Op) {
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

    pub(super) fn shown(&self) -> (Option<SessionKey>, Option<BlockKey>) {
        let server = self.rt.state.server().unwrap();
        (
            server.session(),
            server.pane.as_ref().map(|pane| pane.block),
        )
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
    phone.does(|desk| desk.open_block_of_server(work, board));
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

/// A new session is asked for, and its answer comes after the person did
/// `meanwhile`: nothing of that may end in the new shell.
fn goes_on(mut phone: Phone, meanwhile: impl FnOnce(&mut Phone)) {
    let before = phone.shown();
    phone.does(Desk::open_session_on_server);
    let (operation, _) = phone.change();
    meanwhile(&mut phone);
    let (late, _) = phone.scene.makes("phone");
    phone.scene.tell();
    phone.is_done(operation, made(operation, late));
    assert_eq!(phone.shown(), before);
}

#[test]
fn who_types_or_closes_the_page_meanwhile_stays_in_their_program() {
    let shell = Phone::showing(BUILD);
    drop(shell.scene.asked());
    goes_on(shell, |phone| {
        super::type_words(phone, "ls");
        assert_eq!(super::typed(&phone.scene.asked()).len(), 1);
    });
    goes_on(Phone::on_sessions(), |phone| {
        phone.does(Desk::close_phone_navigation);
    });
}

const CLOSE: [u8; 16] = [5; 16];

impl Phone {
    /// Its session is closed. The request's name.
    fn closes(&mut self) -> wire::OperationId {
        let work = self.scene.work;
        self.tap(&format!("phone-two-more-{work}"));
        self.tap("phone-menu-Close");
        let (operation, op) = self.change();
        let Op::Close {
            target,
            undo_for_ms,
            ..
        } = op
        else {
            panic!("{op:?}");
        };
        assert_eq!((target, undo_for_ms), (CloseTarget::Session(work), 10_000));
        operation
    }

    fn undoes(&mut self) {
        let toast = self.rt.state.toasts().front().unwrap().id;
        self.does(|desk| desk.take_offer_of(toast));
        let (_, op) = self.change();
        let close = Some(OperationId::from_bytes(CLOSE));
        assert_eq!(op, Op::UndoClose { close });
    }

    fn offers_undo(&self) -> bool {
        let toast = self.rt.state.toasts().front();
        toast.is_some_and(|toast| toast.options.action.is_some())
    }
}

fn closing(operation: wire::OperationId, again: bool) -> wire::Applied {
    let closing = wire::Closing {
        close: wire::OperationId::from_bytes(CLOSE),
        until: wire::Stamp(1),
    };
    wire::Applied {
        again,
        closing: Some(closing.into()),
        ..applied(operation)
    }
}

#[test]
fn what_is_closed_from_its_menu_can_be_taken_back() {
    let mut phone = Phone::on_sessions();
    phone.tap(&format!("phone-two-more-{}", phone.scene.work));
    phone.picture("session-menu");
    phone.does(Desk::close_phone_menu);
    let operation = phone.closes();
    phone.is_done(operation, closing(operation, false));
    assert_eq!(notice(&phone.rt.state), "Closed release");
    phone.picture("closed-with-undo");
    phone.undoes();
}

#[test]
fn a_close_can_be_taken_back_from_another_computer() {
    let mut phone = Phone::on_sessions();
    let operation = phone.closes();
    phone.is_done(operation, closing(operation, false));
    phone.does(Desk::leave_server);
    phone.undoes();
}

#[test]
fn a_close_that_is_answered_after_its_computer_was_left_offers_undo() {
    let mut phone = Phone::on_sessions();
    let operation = phone.closes();
    phone.does(Desk::leave_server);
    phone.is_done(operation, closing(operation, false));
    assert_eq!(notice(&phone.rt.state), "Closed release on studio");
    phone.undoes();
}

#[test]
fn a_close_that_landed_during_a_break_offers_no_undo() {
    let mut phone = Phone::on_sessions();
    let operation = phone.closes();
    phone.is_done(operation, closing(operation, true));
    assert_eq!(notice(&phone.rt.state), "Closed release");
    assert!(!phone.offers_undo());
}

#[test]
fn a_computer_that_was_left_is_let_go_once_nothing_can_be_taken_back() {
    let mut phone = Phone::on_sessions();
    let operation = phone.closes();
    phone.is_done(operation, closing(operation, false));
    phone.does(Desk::leave_server);
    let left = |phone: &Phone| phone.rt.state.phone.server.given.left.len();
    assert_eq!(left(&phone), 1);
    phone.clock += 10.0;
    phone.turn();
    assert_eq!(left(&phone), 0);
}
