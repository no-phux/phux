//! What the server keeps standing (`[[mirrors]]` and `[[producers]]`,
//! `docs/resource-kinds.md#standing-mirrors`): where it reads the entries,
//! and each entry's restart bookkeeping. The app that runs them keeps them
//! running ([`crate::runtime::apps::terminal::standing::install`]).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_starts_at_once_and_restarts_with_backoff() {
        let t0 = Instant::now();
        let mut slot = Slot::default();
        assert!(slot.due(false, t0), "first start is immediate");
        slot.started = Some(t0);
        assert!(!slot.due(true, t0 + TICK), "running: nothing to do");
        // Dies quickly: waits 1 s, then 2 s after the next quick death.
        let died = t0 + TICK;
        assert!(!slot.due(false, died));
        assert!(!slot.due(false, died + Duration::from_millis(900)));
        assert!(slot.due(false, died + BACKOFF_BASE));
        slot.started = Some(died + BACKOFF_BASE);
        let died = died + BACKOFF_BASE + TICK;
        assert!(!slot.due(false, died));
        assert!(!slot.due(false, died + BACKOFF_BASE));
        assert!(slot.due(false, died + BACKOFF_BASE * 2));
        // A healthy run clears the streak.
        slot.started = Some(died);
        let died = died + HEALTHY_AFTER;
        assert!(!slot.due(false, died));
        assert!(slot.due(false, died + BACKOFF_BASE));
    }
}
