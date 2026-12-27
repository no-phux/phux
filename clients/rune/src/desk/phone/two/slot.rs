//! Where a phone keeps the computer that it shows over protocol 2, and those
//! that it left while they owed something.

use super::OnPhone;
use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::two::Turn;
use crate::two::given::Given;

/// See the [module](self).
#[derive(Debug, Default)]
pub(crate) struct Slot {
    on: Option<Box<OnPhone>>,
    pub(crate) given: Given,
}

impl Phone {
    pub(crate) fn two(&self) -> Option<&OnPhone> {
        self.two.on.as_deref()
    }

    pub(crate) fn two_mut(&mut self) -> Option<&mut OnPhone> {
        self.two.on.as_deref_mut()
    }
}

impl Desk {
    pub(super) fn put_two(&mut self, on: Box<OnPhone>) {
        if let Some(phone) = &mut self.phone {
            phone.two.on = Some(on);
        }
    }

    pub(super) fn take_two(&mut self) -> Option<Box<OnPhone>> {
        self.phone.as_mut()?.two.on.take()
    }

    /// Ask it to say what waits at `to` once this app is closed.
    pub(in crate::desk) fn two_goes_away(&mut self, device: &str, to: serde_json::Value) -> bool {
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        on.is_some_and(|on| on.two.goes_away(device, to))
    }

    /// Go to another computer. This one stays while it owes something.
    pub(crate) fn leave_two(&mut self) {
        let owed = self.take_two().and_then(|on| on.two.leave());
        if let Some(phone) = &mut self.phone {
            phone.two.given.left.extend(owed);
        }
    }

    /// Say what became of the things that were given to computers that are
    /// not on the screen any more.
    pub(super) fn poll_left(&mut self) -> bool {
        let Some(phone) = &mut self.phone else {
            return false;
        };
        let mut refused = Vec::new();
        phone.two.given.left.retain_mut(|two| {
            refused.extend(two.poll_left());
            two.owes()
        });
        self.took_turn(Turn {
            changed: !refused.is_empty(),
            refused,
            ..Turn::default()
        })
    }
}
