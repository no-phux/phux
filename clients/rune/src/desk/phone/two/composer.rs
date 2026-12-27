//! A draft for a block over protocol 2. The field and the drafts are those of
//! 1.x ([`crate::desk::phone::composer`]). What became of one is said where
//! that of everything is ([`crate::two::given`]).

use phux_client::blocks::Became;
use phux_client_runtime::control::DeliveryOutcome;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::v2::BlockRef;

use crate::desk::Desk;
use crate::desk::phone::composer::Owner;
use crate::keys;
use crate::two::given::{What, paste};

impl Desk {
    /// Put it into the program that runs in `block` now, with Enter after
    /// it. Its number, unless it was refused at once.
    pub(in crate::desk::phone) fn send_draft_to_two(
        &mut self,
        block: BlockRef,
        text: &str,
    ) -> Option<u64> {
        let place = self.place_of_two().filter(|place| place.block() == block);
        let composer = &mut self.phone.as_mut()?.composer;
        composer.sent += 1;
        let number = composer.sent;
        let enter = InputEvent::Key(keys::pressed(PhysicalKey::Enter));
        let refusals = self.input_refusals;
        self.give(What::Draft(number), place, &[paste(text), enter]);
        (self.input_refusals == refusals).then_some(number)
    }

    /// Whether to keep the drafts that were sent.
    pub(super) fn settle_drafts(&mut self, sent: Vec<(u64, Became)>) {
        for (number, how) in sent {
            let outcome = match how {
                Became::Done(_) => DeliveryOutcome::Delivered,
                Became::Refused(_) | Became::NotTaken(_) | Became::NotSent(_) => {
                    DeliveryOutcome::Refused
                }
                Became::Unknown(_) => DeliveryOutcome::Unknown,
            };
            let is_ours = |owner: &Owner| matches!(owner, Owner::Block(_));
            self.settle_draft(number, is_ours, outcome, None);
        }
    }
}
