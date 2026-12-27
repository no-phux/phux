use super::{
    Bytes, IDLE_POLL, PtyEvent, TerminalActor, armed_interval, icount_join_pty_burst,
    join_pty_burst,
};

mod tick_rearm_tests {
    use super::{IDLE_POLL, armed_interval};

    /// Re-arming a long-disarmed tick owes exactly one tick (`Delay`), not
    /// every missed period.
    #[tokio::test(start_paused = true)]
    async fn disarming_the_tick_does_not_bank_a_stampede_of_catch_up_ticks() {
        let mut tick = armed_interval(IDLE_POLL).await;

        // An hour with the arm's precondition false: nothing polls the timer.
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;

        // Count ticks ready without the paused clock advancing.
        let mut immediate = 0_u32;
        while tokio::time::timeout(std::time::Duration::ZERO, tick.tick())
            .await
            .is_ok()
        {
            immediate += 1;
            // Bail out early on a regression.
            if immediate > 8 {
                break;
            }
        }

        assert_eq!(
            immediate, 1,
            "re-arming a long-disarmed tick must yield one catch-up tick, not one per \
             missed period",
        );
    }
}

mod input_snapshot_fast_path_tests {
    use std::time::Instant;

    use super::{Bytes, PtyEvent, TerminalActor};

    async fn feed(actor: &mut TerminalActor, bytes: &'static [u8]) {
        let goes_on = actor
            .service_pty_event(Some(PtyEvent::Bytes {
                chunk: Bytes::from_static(bytes),
                read_at: Instant::now(),
            }))
            .await
            .is_continue();
        assert!(goes_on);
    }

    /// Only a mode change publishes the snapshot: plain echo does not, and a
    /// CSI split across chunks publishes on the chunk that completes it.
    #[tokio::test]
    async fn only_a_mode_change_publishes_the_snapshot() {
        let bundle = TerminalActor::new(80, 24).expect("actor");
        let mut actor = bundle.actor;
        let mut snapshots = actor.process.input_snapshot_tx.subscribe();
        snapshots.borrow_and_update();

        feed(&mut actor, b"hello").await;
        assert!(
            !snapshots.has_changed().expect("publisher alive"),
            "plain text does not change encoder modes"
        );

        feed(&mut actor, b"\x1b[?2004h").await;
        assert!(snapshots.has_changed().expect("publisher alive"));
        assert!(snapshots.borrow_and_update().bracketed_paste);

        feed(&mut actor, b"a").await;
        assert!(!snapshots.has_changed().expect("publisher alive"));

        // An open sequence has changed nothing yet.
        feed(&mut actor, b"\x1b").await;
        assert!(!snapshots.has_changed().expect("publisher alive"));
        assert!(snapshots.borrow().bracketed_paste);

        feed(&mut actor, b"[?2004l").await;
        assert!(snapshots.has_changed().expect("publisher alive"));
        assert!(!snapshots.borrow_and_update().bracketed_paste);

        feed(&mut actor, b"z").await;
        assert!(!snapshots.has_changed().expect("publisher alive"));
    }
}

mod pty_burst_tests {
    use super::{Bytes, join_pty_burst};

    /// A lone chunk is forwarded without a copy; a burst joins in order into
    /// one buffer, through the instruction-count entry point too.
    #[test]
    fn a_burst_joins_in_order_and_a_lone_chunk_is_not_copied() {
        let first = Bytes::from_static(b"abc");
        let lone = join_pty_burst(first.clone(), &[], first.len());
        assert_eq!(lone.as_ptr(), first.as_ptr(), "a lone chunk moves through");

        let rest = [Bytes::from_static(b"de"), Bytes::from_static(b"fghi")];
        let joined = join_pty_burst(first.clone(), &rest, 9);
        assert_eq!(&joined[..], b"abcdefghi");
        assert_eq!(
            &super::icount_join_pty_burst(vec![first, rest[0].clone()])[..],
            b"abcde"
        );
    }
}
