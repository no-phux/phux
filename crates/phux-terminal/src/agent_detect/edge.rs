//! An observation the actor publishes only when it changed.

/// The last value the actor enqueued and the newer observation waiting for
/// it. The filter advances only once the actor really enqueued a value, so
/// a full queue never loses a change.
#[derive(Debug)]
pub(crate) struct Edge<T> {
    sent: Option<T>,
    pending: Option<T>,
}

impl<T> Default for Edge<T> {
    fn default() -> Self {
        Self {
            sent: None,
            pending: None,
        }
    }
}

impl<T: PartialEq> Edge<T> {
    /// Record a fresh observation: pending when it differs from what was
    /// last sent, and nothing (dropping any stale pending value) otherwise.
    pub(crate) fn observe(&mut self, value: T) {
        self.pending = (self.sent.as_ref() != Some(&value)).then_some(value);
    }

    /// The newest value: the one waiting to be sent, else the last sent.
    pub(crate) const fn latest(&self) -> Option<&T> {
        match &self.pending {
            Some(value) => Some(value),
            None => self.sent.as_ref(),
        }
    }

    /// Take the observation waiting to be sent.
    pub(crate) const fn take(&mut self) -> Option<T> {
        self.pending.take()
    }

    /// Offer the last sent value again: what the receiver derives from it
    /// changed.
    pub(crate) fn resend(&mut self) {
        if self.pending.is_none() {
            self.pending = self.sent.take();
        }
    }

    /// The actor enqueued `value`: it is now the one to differ from.
    pub(crate) fn sent(&mut self, value: T) {
        self.sent = Some(value);
    }

    /// The enqueue failed: offer `value` again on the next tick, unless a
    /// newer observation already replaced it.
    pub(crate) fn retry(&mut self, value: T) {
        self.pending.get_or_insert(value);
    }
}

#[cfg(test)]
mod tests {
    use super::Edge;

    #[test]
    fn only_a_change_from_what_was_sent_is_pending() {
        let mut edge = Edge::default();
        edge.observe(1);
        assert_eq!(edge.take(), Some(1));
        edge.retry(1);
        assert_eq!(edge.take(), Some(1), "a failed send is offered again");
        edge.sent(1);
        edge.observe(1);
        assert_eq!(edge.take(), None, "unchanged");
        edge.observe(2);
        edge.observe(1);
        assert_eq!(edge.take(), None, "changed back before it was sent");
        edge.resend();
        assert_eq!(edge.take(), Some(1), "offered again on request");
    }
}
