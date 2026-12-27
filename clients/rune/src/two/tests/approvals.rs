//! What waits for the owner's yes, in the Inbox of the phone.

use phux_client::blocks::{Became, Once, State};
use phux_protocol::approvals::{Approval, Requester};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{APPROVALS, ApprovalsAsked};
use phux_protocol::wire::frame::ErrorCode;

use super::{BUILD, Phone};
use crate::desk::Desk;
use crate::desk::phone::Phone as DeskPhone;
use crate::test_support::notice;

fn held(id: char) -> Approval {
    let now = std::time::SystemTime::now();
    let now = now.duration_since(std::time::UNIX_EPOCH).unwrap();
    let now = u64::try_from(now.as_millis()).unwrap();
    Approval {
        id: id.to_string().repeat(32),
        requester: Requester {
            client: 4,
            credential_id: None,
            client_name: Some("claude".to_owned()),
        },
        method: "BLOCK_CALL".to_owned(),
        signal: None,
        subjects: vec!["block:0a0a0a".to_owned()],
        says: Some("Send input to 'build' in 'release'".to_owned()),
        sent: Some("git push origin main".to_owned()),
        credential: None,
        requested_at_ms: now,
        expires_at_ms: now + 120_500,
    }
}

impl Phone {
    /// The request for the list that is open: its number, and what it has
    /// seen.
    fn listens(&self) -> (u32, Option<u64>) {
        let (_, said) = self.scene.asked();
        let asks = said.into_iter().filter_map(|message| match message {
            FromClient::BlockRead(call) if call.method == APPROVALS => {
                let asked: ApprovalsAsked = serde_json::from_slice(&call.args.bytes).unwrap();
                Some((call.request_id, asked.seen))
            }
            _ => None,
        });
        let [ask] = asks.collect::<Vec<_>>().try_into().unwrap();
        ask
    }

    /// With one approval in its open Inbox, and the request for the next
    /// list.
    fn asked_for_a_yes() -> (Self, Approval) {
        let mut phone = Self::new();
        phone.scene.comes();
        phone.turn();
        let (number, seen) = phone.listens();
        assert_eq!(seen, None);
        let one = held('a');
        phone.scene.holds(number, 3, vec![one.clone()]);
        phone.turn();
        assert_eq!(phone.listens().1, Some(3), "it hears of the next");
        // Longer than the turns of a test that takes it back.
        phone.rt.state.file.answer_hold_ms = Some(5000);
        phone.tap("phone-inbox");
        (phone, one)
    }

    fn press(&mut self, word: &str, one: &Approval) {
        self.tap(&format!("decide-{word}-{}", one.id));
    }

    /// The decisions that went out.
    fn decided(&self) -> Vec<(phux_protocol::v2::OperationId, String, bool)> {
        let (once, _) = self.scene.asked();
        let decided = once.into_iter().filter_map(|(operation, once)| match once {
            Once::Decide { id, approve } => Some((operation, id, approve)),
            _ => None,
        });
        decided.collect()
    }

    /// The time in which it can be taken back is over.
    fn waits(&mut self) {
        self.clock += 6.0;
        self.turn();
    }
}

#[test]
fn an_approval_is_shown_and_decided_once() {
    let (mut phone, one) = Phone::asked_for_a_yes();
    assert_eq!(phone.rt.state.two().unwrap().needs_you(), 1);
    phone.picture("approval");
    phone.press("Approve", &one);
    phone.picture("approval-held");
    assert!(phone.decided().is_empty(), "it can be taken back");
    phone.waits();
    let [(operation, id, approve)] = phone.decided().try_into().unwrap();
    assert_eq!((id, approve), (one.id.clone(), true));
    phone.press("Deny", &one);
    phone.waits();
    assert!(phone.decided().is_empty(), "it is on its way");
    let why = "the connection broke".to_owned();
    phone.scene.became(operation, Became::Unknown(why));
    phone.turn();
    assert_eq!(
        notice(&phone.rt.state),
        "Maybe not done: the connection broke"
    );
    phone.press("Deny", &one);
    phone.waits();
    assert!(!phone.decided()[0].2);
}

#[test]
fn a_decision_that_is_undone_is_never_sent() {
    let (mut phone, one) = Phone::asked_for_a_yes();
    phone.press("Approve", &one);
    phone.tap("answer-undo");
    phone.waits();
    assert!(phone.decided().is_empty());
}

#[test]
fn a_decision_goes_to_its_computer_when_the_person_leaves_it() {
    let (mut phone, one) = Phone::asked_for_a_yes();
    phone.press("Deny", &one);
    phone.does(Desk::leave_two);
    assert_eq!(phone.decided().len(), 1);
}

#[test]
fn a_device_that_may_not_decide_is_told_nothing_and_asks_once() {
    let mut phone = Phone::showing(BUILD);
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    let (number, _) = phone.listens();
    phone.scene.refuses(number, "only the owner may");
    phone.turn();
    assert!(phone.rt.state.toasts().front().is_none());
    assert_eq!(phone.rt.state.two().unwrap().needs_you(), 0);
    assert!(phone.scene.asked().1.is_empty());
}

/// Else an approval would wait unseen until the next connection.
#[test]
fn a_list_that_did_not_come_is_asked_for_again() {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    let (number, _) = phone.listens();
    let code = ErrorCode::InternalError;
    phone.scene.fails(number, code, "it broke");
    phone.turn();
    let on = phone.rt.state.phone.as_mut().and_then(DeskPhone::two_mut);
    assert!(on.unwrap().two.listen_again().is_some());
}
