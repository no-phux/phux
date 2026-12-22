//! The wait for a session's arrangement.
//!
//! Until the arrangement arrives the window shows the focused pane alone,
//! filling the stage. Sized like that, the pane would be resized to the
//! whole stage and then to its tile a moment later. So its size waits,
//! [`ARRANGEMENT_WAIT`] at most, from the moment there is a pane to size.
//!
//! The arrangement is on its way in two cases: the session names one the
//! replica does not hold, or the server keeps arrangements and has not
//! said yet what the session names. The second comes first on a new
//! connection, where the attach's own list of sessions carries no
//! arrangement at all.

use std::time::Duration;

use phux_client_runtime::Client;
use rune::Tx;

use super::super::Desk;

/// The longest the panes' sizes wait for the session's arrangement. Past
/// it the pane shown alone is sized as it stands: an arrangement that
/// never comes must not leave it at another client's size.
pub(crate) const ARRANGEMENT_WAIT: f64 = 0.5;

/// The session whose arrangement the fits wait for, and until when.
pub(crate) type Awaited = Option<(u32, f64)>;

impl Desk {
    /// Forget the wait under way, as a session coming on screen starts.
    #[cfg(test)]
    pub(crate) const fn forget_arrangement_wait(&mut self) {
        self.connection.pointer.resize.converge.awaited = None;
    }

    /// The session on screen when its arrangement is still on its way. A
    /// phone's pane fills its stage whatever the arrangement says.
    fn arrangement_owed(&self, client: &Client) -> Option<u32> {
        if self.phone.is_some() {
            return None;
        }
        let session = self.displayed_session()?;
        let named = (self.connection.topology.as_ref())
            .and_then(|topology| topology.session(session)?.arrangement);
        let owed = client.with_control(|control| {
            let organization = control.organization();
            let unsaid = control.organization_supported() && organization.authority().is_none();
            unsaid || named.is_some_and(|key| organization.arrangement(&key).is_none())
        });
        owed.then_some(session)
    }

    /// Whether the pane standing in for the arrangement could be sized
    /// now: it has a view and a rect. The wait starts here, not while
    /// there is nothing to hold back.
    fn stand_in_ready(&self) -> bool {
        self.shown_resource().is_some_and(|pane| {
            self.view_of(pane).is_some() && self.connection.areas.contains_key(pane)
        })
    }

    /// Whether the panes' sizes wait: what shows is one pane standing in
    /// for an arrangement on its way. Waits [`ARRANGEMENT_WAIT`] at most.
    pub(super) fn fits_await_arrangement(&mut self, client: &Client) -> bool {
        let owed = self.arrangement_owed(client);
        let ready = owed.is_some() && self.stand_in_ready();
        let clock = self.clock;
        let awaited = &mut self.connection.pointer.resize.converge.awaited;
        let Some(session) = owed else {
            *awaited = None;
            return false;
        };
        if let Some((_, until)) = awaited.as_ref().filter(|(waited, _)| *waited == session) {
            return clock < *until;
        }
        if !ready {
            return true;
        }
        *awaited = Some((session, clock + ARRANGEMENT_WAIT));
        // A layout callback runs after the poll and has no Tx: post another
        // frame so the poll arms the deadline.
        if let Some(waker) = &self.waker {
            waker();
        }
        true
    }

    /// Wake to size the pane standing in for an arrangement that did not
    /// come in time.
    pub(super) fn wake_arrangement(&self, tx: &mut Tx) {
        let awaited = &self.connection.pointer.resize.converge.awaited;
        if let Some(left) = awaited.as_ref().map(|(_, until)| until - self.clock)
            && left > 0.0
        {
            tx.wake_after(Duration::from_secs_f64(left));
        }
    }
}
