//! How many connections one device has.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// How many it may have at once.
pub const SEATS: usize = 32;

/// The places that are taken, by device.
#[derive(Debug, Default)]
pub struct Seats(RefCell<BTreeMap<String, usize>>);

/// The place of one connection, until it is dropped.
#[derive(Debug)]
pub struct Seat {
    seats: Rc<Seats>,
    /// The device that has it. The user's own programs need none.
    of: Option<String>,
}

impl Seats {
    /// Whether no device is here.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// One for that device, or `None` when it has `most` already. Whoever needs
    /// none always gets one.
    #[must_use]
    pub fn take(self: &Rc<Self>, of: Option<String>, most: usize) -> Option<Seat> {
        if let Some(of) = &of {
            let mut seats = self.0.borrow_mut();
            let taken = seats.entry(of.clone()).or_default();
            if *taken >= most {
                return None;
            }
            *taken += 1;
        }
        Some(Seat {
            seats: self.clone(),
            of,
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let Some(of) = &self.of else {
            return;
        };
        let mut seats = self.seats.0.borrow_mut();
        let left = seats.get(of).map_or(0, |taken| taken.saturating_sub(1));
        if left == 0 {
            seats.remove(of);
        } else {
            seats.insert(of.clone(), left);
        }
    }
}
