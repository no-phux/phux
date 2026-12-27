//! `phux resource wait`: wait for one resource's process to end, race-free
//! and resumable, from the event journal plus a level read (ADR-0123,
//! ADR-0124).
//!
//! Per connection: subscribe (from the cursor's `seq` when it belongs to this
//! incarnation, else [`NO_REPLAY`]), then `GET_STATE`. An exit facet answers
//! `exited`; a live pane waits for its exit or close event; an absence is
//! `gone` once any replay has reached the snapshot's journal head,
//! since the state answer can overtake the replay. A replay gap marks
//! evidence lost; a live gap resumes on a fresh connection from the last
//! `seq` accounted for. Subscribing before the cut means every exit is in the
//! snapshot, the replay, or the stream. The caller's [`Deadline`] bounds it
//! all, and the cursor reached rides both the answer and the error.

/// `schema_version` of the `resource wait --json` document.
pub const WAIT_SCHEMA_VERSION: u32 = 1;

/// How the process ended. A fact the client could not learn is `None`,
/// never a guess.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct ExitReport {
    /// `_exit(n)` status.
    pub status: Option<i32>,
    /// Terminating signal.
    pub signal: Option<i32>,
    /// Why the process ended, in the `RESOURCE_CLOSED.reason` vocabulary.
    pub reason: Option<&'static str>,
    /// When it ended, Unix milliseconds.
    pub exited_at_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::frame::{Command, ControlAction, EventStamp};
    use phux_protocol::wire::info::SessionSnapshot;
    use tokio::net::UnixListener;

    use super::*;
    use crate::testkit::{EndOfScript, ScriptSpec, ScriptedServer, serve_one};

    const SERVER_ID: [u8; 4] = [0xab, 0xcd, 0x01, 0x02];

    fn pane() -> ResourceId {
        ResourceId::local(7)
    }

    fn snapshot(resources: Vec<ResourceInfo>) -> SessionSnapshot {
        SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
            .with_resources(resources)
    }

    fn live() -> SessionSnapshot {
        snapshot(vec![ResourceInfo::new(pane(), WindowId::new(1), 80, 24)])
    }

    fn absent() -> SessionSnapshot {
        snapshot(Vec::new())
    }

    fn retained(status: i32) -> SessionSnapshot {
        snapshot(vec![
            ResourceInfo::new(pane(), WindowId::new(1), 80, 24)
                .with_lifecycle(ResourceLifecycle::Exited)
                .with_exit(Some(
                    ExitFacet::new(1_000, 9_000).with_exit_status(Some(status)),
                )),
        ])
    }

    fn journal_spec() -> ScriptSpec {
        ScriptSpec::new().server_id(SERVER_ID.to_vec())
    }

    fn event_for(terminal: ResourceId, event: AgentEvent, seq: u64) -> FrameKind {
        FrameKind::Event {
            terminal: Some(terminal),
            event,
            stamp: Some(Box::new(EventStamp::new(seq, 5_000 + seq))),
        }
    }

    fn event(event: AgentEvent, seq: u64) -> FrameKind {
        event_for(pane(), event, seq)
    }

    fn closed(status: i32, seq: u64) -> FrameKind {
        event(
            AgentEvent::ResourceClosed {
                exit_status: Some(status),
            },
            seq,
        )
    }

    fn gap(first_missing: u64, last_missing: u64) -> FrameKind {
        FrameKind::Event {
            terminal: Some(pane()),
            event: AgentEvent::JournalGap {
                first_missing,
                last_missing,
            },
            stamp: None,
        }
    }

    fn cursor(seq: u64) -> Cursor {
        Cursor::new(SERVER_ID.to_vec(), seq).unwrap()
    }

    async fn run(
        spec: ScriptSpec,
        after: Option<Cursor>,
        budget: Duration,
    ) -> (Result<ResourceWait, ResourceWaitError>, Vec<FrameKind>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) = serve_one(dir.path(), spec);
        let result =
            wait_for_exit(&socket, pane(), after.as_ref(), Deadline::new(Some(budget))).await;
        let seen = server.await.expect("scripted server");
        (result, seen)
    }

    /// Two scripted connections, one after the other: the wait reconnects.
    async fn run_twice(
        first: ScriptSpec,
        second: ScriptSpec,
        after: Option<Cursor>,
    ) -> (
        Result<ResourceWait, ResourceWaitError>,
        Vec<FrameKind>,
        Vec<FrameKind>,
    ) {
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("wait.sock");
        let listener = UnixListener::bind(&socket).expect("bind scripted server");
        let server = tokio::spawn(async move {
            let one = ScriptedServer::accept(&listener, first).await;
            let two = ScriptedServer::accept(&listener, second).await;
            (one, two)
        });
        let result = wait_for_exit(
            &socket,
            pane(),
            after.as_ref(),
            Deadline::new(Some(Duration::from_secs(20))),
        )
        .await;
        let (one, two) = server.await.expect("scripted server");
        (result, one, two)
    }

    fn subscribed_after(seen: &[FrameKind]) -> Option<u64> {
        seen.iter()
            .find_map(|frame| match frame {
                FrameKind::SubscribeEvents {
                    terminal: Some(id),
                    after_seq,
                } if *id == pane() => Some(*after_seq),
                _ => None,
            })
            .expect("the wait subscribes to the resource")
    }

    fn state_reads(seen: &[FrameKind]) -> usize {
        seen.iter()
            .filter(|frame| {
                matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::GetState { .. },
                        ..
                    }
                )
            })
            .count()
    }

    #[tokio::test]
    async fn resource_wait_returns_exited_when_the_pane_already_has_an_exit_facet() {
        let spec = journal_spec().state(retained(42).with_journal_head(Some(30)));
        let (result, seen) = run(spec, None, Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(wait.outcome, WaitOutcome::Exited);
        assert!(wait.retained);
        let exit = wait.exit.expect("exit");
        assert_eq!(exit.status, Some(42));
        assert_eq!(exit.reason, Some("exited"));
        assert_eq!(exit.exited_at_ms, Some(1_000));
        // Subscribe strictly before the read, on the one connection.
        let subscribe = seen
            .iter()
            .position(|frame| matches!(frame, FrameKind::SubscribeEvents { .. }))
            .expect("subscribe");
        let read = seen
            .iter()
            .position(|frame| matches!(frame, FrameKind::Command { .. }))
            .expect("read");
        assert!(subscribe < read, "subscribe-before-snapshot: {seen:?}");
        assert_eq!(
            subscribed_after(&seen),
            Some(NO_REPLAY),
            "no cursor: journal semantics, no replay"
        );
        assert_eq!(
            wait.cursor.expect("cursor").to_string(),
            "abcd0102:30",
            "a wait that saw no event resumes from the head, not from 0"
        );
    }

    #[tokio::test]
    async fn resource_wait_resumes_from_a_cursor_and_replays_the_close() {
        let spec = journal_spec()
            .push(closed(3, 41))
            .state(absent().with_journal_head(Some(41)));
        let (result, seen) = run(spec, Some(cursor(40)), Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(subscribed_after(&seen), Some(40));
        assert_eq!(
            wait.outcome,
            WaitOutcome::Exited,
            "the replayed close beats `gone`"
        );
        assert!(!wait.retained);
        let exit = wait.exit.expect("exit");
        assert_eq!(exit.status, Some(3));
        assert_eq!(exit.exited_at_ms, Some(5_041));
        assert_eq!(wait.cursor.expect("cursor").seq(), 41);
        assert!(!wait.cursor_void);
    }

    /// The state answer overtakes the replay and the close arrives after it:
    /// the wait keeps reading through the head.
    #[tokio::test]
    async fn a_state_answer_that_overtakes_the_replay_waits_for_the_head() {
        let bells: Vec<FrameKind> = (41..=45).map(|seq| event(AgentEvent::Bell, seq)).collect();
        let mut rest: Vec<FrameKind> = (46..=48).map(|seq| event(AgentEvent::Bell, seq)).collect();
        rest.push(closed(5, 49));
        let spec = journal_spec()
            .extend(bells)
            .state(absent().with_journal_head(Some(49)))
            .push_after_state(rest);
        let (result, seen) = run(spec, Some(cursor(40)), Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(state_reads(&seen), 1);
        assert_eq!(wait.outcome, WaitOutcome::Exited, "not gone: {wait:?}");
        assert_eq!(wait.exit.expect("exit").status, Some(5));
        assert_eq!(wait.cursor.expect("cursor").seq(), 49);
    }

    /// Once the replay reaches the head with no close in it, the absence is
    /// honest.
    #[tokio::test]
    async fn a_replay_that_reaches_the_head_without_a_close_is_gone() {
        let spec = journal_spec()
            .push(event(AgentEvent::Bell, 41))
            .state(absent().with_journal_head(Some(43)))
            .push_after_state(vec![
                event_for(ResourceId::local(99), AgentEvent::Bell, 42),
                event(AgentEvent::Bell, 43),
            ]);
        let (result, _seen) = run(spec, Some(cursor(40)), Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(wait.outcome, WaitOutcome::Gone);
        assert_eq!(wait.cursor.expect("cursor").seq(), 43);
    }

    /// A gap during the replay is the journal's eviction: the range is
    /// covered, not a reason to reconnect.
    #[tokio::test]
    async fn an_eviction_gap_during_the_replay_covers_its_range() {
        let spec = journal_spec()
            .state(absent().with_journal_head(Some(50)))
            .push_after_state(vec![gap(41, 50)]);
        let (result, seen) = run(spec, Some(cursor(40)), Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(state_reads(&seen), 1, "no reconnect for an eviction gap");
        assert_eq!(wait.outcome, WaitOutcome::Gone);
        assert!(
            wait.evidence_lost,
            "the evicted range may have held the close"
        );
        assert_eq!(wait.to_json()["evidence_lost"], true);
        assert_eq!(wait.cursor.expect("cursor").seq(), 50);
    }

    /// The head is per connection: events on other terminals do
    /// not raise it, so a head at or below the cursor is caught up and a
    /// closed pane's absence answers `gone` at once, not at the deadline.
    #[tokio::test]
    async fn a_head_owned_by_another_terminal_is_gone_not_a_timeout() {
        let started = std::time::Instant::now();
        let spec = journal_spec().state(absent().with_journal_head(Some(35)));
        let (result, seen) = run(spec, Some(cursor(40)), Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(subscribed_after(&seen), Some(40));
        assert_eq!(wait.outcome, WaitOutcome::Gone);
        assert!(!wait.evidence_lost);
        assert_eq!(wait.cursor.expect("cursor").seq(), 40, "never moves back");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no deadline wait"
        );
    }

    /// A gap past the head is live even while the client is still taking
    /// the replay: it reconnects and recovers the close the gap hid.
    #[tokio::test]
    async fn a_gap_past_the_head_reconnects_and_recovers_the_close() {
        let mut replay: Vec<FrameKind> =
            (41..=50).map(|seq| event(AgentEvent::Bell, seq)).collect();
        replay.push(gap(51, 60));
        let first = journal_spec()
            .extend(replay)
            .state(live().with_journal_head(Some(50)));
        let second = journal_spec()
            .push(closed(4, 55))
            .state(absent().with_journal_head(Some(55)));
        let (result, one, two) = run_twice(first, second, Some(cursor(40))).await;
        let wait = result.expect("wait");
        assert_eq!(subscribed_after(&one), Some(40));
        assert_eq!(
            subscribed_after(&two),
            Some(50),
            "resumes from the last seq it accounted for"
        );
        assert_eq!(wait.outcome, WaitOutcome::Exited, "not swallowed: {wait:?}");
        assert_eq!(wait.exit.expect("exit").status, Some(4));
        assert!(!wait.evidence_lost);
    }

    /// A gap past the head that every connection repeats ends at the
    /// deadline, and the reconnects back off instead of spinning.
    #[tokio::test]
    async fn a_gap_past_the_head_on_every_connection_ends_at_the_deadline() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("wait.sock");
        let listener = UnixListener::bind(&socket).expect("bind scripted server");
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&connections);
        let server = tokio::spawn(async move {
            loop {
                let spec = journal_spec()
                    .state(live().with_journal_head(Some(10)))
                    .push_after_state(vec![gap(11, 12)]);
                let _ = ScriptedServer::accept(&listener, spec).await;
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        let wait = wait_for_exit(
            &socket,
            pane(),
            Some(&cursor(10)),
            Deadline::new(Some(Duration::from_millis(600))),
        )
        .await
        .expect("wait");
        server.abort();
        assert_eq!(wait.outcome, WaitOutcome::TimedOut);
        assert_eq!(wait.cursor.expect("cursor").seq(), 10);
        let made = connections.load(Ordering::SeqCst);
        assert!((1..10).contains(&made), "backs off: {made} connections");
    }

    #[tokio::test]
    async fn a_cursor_from_another_incarnation_is_void_and_falls_back_to_the_level_read() {
        let foreign = Cursor::new(vec![0x99; 4], 40).unwrap();
        let (result, seen) = run(
            journal_spec().state(retained(0).with_journal_head(Some(12))),
            Some(foreign),
            Duration::from_secs(20),
        )
        .await;
        let wait = result.expect("wait");
        assert_eq!(
            subscribed_after(&seen),
            Some(NO_REPLAY),
            "a void cursor is not sent"
        );
        assert!(wait.cursor_void);
        assert_eq!(wait.outcome, WaitOutcome::Exited);
        let fresh = wait.cursor.expect("fresh cursor");
        assert_eq!(fresh.server_id(), SERVER_ID);
        assert_eq!(fresh.seq(), 12);
    }

    /// A live `journal_gap` (a mailbox overflow) may hide a close the ring
    /// still holds, and the subscription never re-delivers it: the wait
    /// resumes on a fresh connection from the last `seq` it accounted for.
    #[tokio::test]
    async fn a_live_gap_resumes_on_a_fresh_connection_from_the_last_seq_seen() {
        let first = journal_spec()
            .states([live().with_journal_head(Some(10)), absent()])
            .push_after_state(vec![gap(11, 12)]);
        let second = journal_spec()
            .push(closed(4, 11))
            .state(absent().with_journal_head(Some(12)));
        let (result, one, two) = run_twice(first, second, None).await;
        let wait = result.expect("wait");
        assert_eq!(subscribed_after(&one), Some(NO_REPLAY));
        assert_eq!(
            subscribed_after(&two),
            Some(10),
            "the second connection resumes from the cut"
        );
        assert_eq!(
            wait.outcome,
            WaitOutcome::Exited,
            "the recovered close, not `gone`"
        );
        assert_eq!(wait.exit.expect("exit").status, Some(4));
    }

    #[tokio::test]
    async fn a_live_exit_event_rereads_for_the_retained_facet() {
        let exited = event(
            AgentEvent::TerminalControl {
                lifecycle: ResourceLifecycle::Exited,
                exit_status: Some(9),
                input_holder: None,
                action: ControlAction::Exited,
                actor: None,
            },
            12,
        );
        let spec = journal_spec()
            .states([live(), retained(9)])
            .push_after_state(vec![exited]);
        let (result, seen) = run(spec, None, Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(state_reads(&seen), 2);
        assert!(wait.retained);
        assert_eq!(wait.exit.expect("exit").exited_at_ms, Some(1_000));
        assert_eq!(wait.cursor.expect("cursor").seq(), 12);
    }

    #[tokio::test]
    async fn a_live_close_answers_without_another_read() {
        let spec = journal_spec()
            .state(live())
            .push_after_state(vec![closed(1, 20)]);
        let (result, seen) = run(spec, None, Duration::from_secs(20)).await;
        let wait = result.expect("wait");
        assert_eq!(state_reads(&seen), 1);
        assert_eq!(wait.outcome, WaitOutcome::Exited);
        assert!(!wait.retained);
        assert_eq!(wait.exit.expect("exit").status, Some(1));
    }

    #[tokio::test]
    async fn resource_wait_reports_gone_for_an_unknown_id() {
        let (result, _seen) = run(
            journal_spec().state(absent()),
            None,
            Duration::from_secs(20),
        )
        .await;
        let wait = result.expect("wait");
        assert_eq!(wait.outcome, WaitOutcome::Gone);
        assert!(wait.exit.is_none());
        assert_eq!(wait.to_json()["outcome"], "gone");
    }

    #[tokio::test]
    async fn an_absence_in_a_partial_view_is_not_gone() {
        let spec = journal_spec()
            .degradation_notice("satellite edge is unreachable")
            .state(absent());
        let (result, _seen) = run(spec, None, Duration::from_secs(20)).await;
        let err = result.expect_err("partial view");
        assert!(
            matches!(&err.cause, WaitFailure::PartialView(notices) if notices.len() == 1),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn the_deadline_times_out_a_live_pane_and_keeps_the_cursor() {
        let (result, _seen) = run(
            journal_spec().state(live()),
            Some(cursor(17)),
            Duration::from_millis(150),
        )
        .await;
        let wait = result.expect("wait");
        assert_eq!(wait.outcome, WaitOutcome::TimedOut);
        assert!(wait.exit.is_none());
        assert_eq!(wait.cursor.as_ref().expect("cursor").seq(), 17);
        let doc = wait.to_json();
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["resource"], "@7");
        assert_eq!(doc["cursor"], "abcd0102:17");
        assert!(doc["exit"].is_null());
    }

    /// An exit or close the wait saw before its deadline answers `exited`
    /// even when the confirming read never came back.
    #[test]
    fn a_timeout_after_an_observed_exit_reports_exited() {
        let mut progress = Progress::new(pane(), None);
        progress.observe(&event(
            AgentEvent::TerminalControl {
                lifecycle: ResourceLifecycle::Exited,
                exit_status: Some(2),
                input_holder: None,
                action: ControlAction::Exited,
                actor: None,
            },
            8,
        ));
        let wait = progress.finish(None, Duration::from_secs(1));
        assert_eq!(wait.outcome, WaitOutcome::Exited);
        assert!(wait.retained, "an exit notice without a close is retained");
        assert_eq!(wait.exit.expect("exit").status, Some(2));

        let mut closed_first = Progress::new(pane(), None);
        closed_first.observe(&closed(6, 9));
        let wait = closed_first.finish(None, Duration::from_secs(1));
        assert_eq!(wait.outcome, WaitOutcome::Exited);
        assert!(!wait.retained);
    }

    /// A wait cut short by an error still names where it got to.
    #[tokio::test]
    async fn an_error_carries_the_cursor_it_reached() {
        let spec = journal_spec().end(EndOfScript::HangUp);
        let (result, _seen) = run(spec, Some(cursor(5)), Duration::from_secs(20)).await;
        let err = result.expect_err("the server hung up before the answer");
        assert!(matches!(err.cause, WaitFailure::Attach(_)), "{err:?}");
        assert_eq!(err.cursor.expect("cursor").seq(), 5);
    }

    /// A refused state read, or a subscription refused with an uncorrelated
    /// `PERMISSION_DENIED`, ends the wait at once as
    /// denied rather than at the deadline.
    #[tokio::test]
    async fn a_refusal_ends_the_wait_promptly_as_denied() {
        let refusal = FrameKind::Error {
            request_id: None,
            code: ErrorCode::PermissionDenied,
            message: "permission denied".to_owned(),
        };
        for spec in [
            journal_spec().refuse_state(ErrorCode::PermissionDenied, "permission denied"),
            journal_spec().push(refusal).state(live()),
        ] {
            let started = std::time::Instant::now();
            let (result, _seen) = run(spec, None, Duration::from_secs(20)).await;
            let err = result.expect_err("denied");
            assert!(
                matches!(&err.cause, WaitFailure::Denied(message) if message == "permission denied"),
                "{err:?}"
            );
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "no deadline wait"
            );
        }
    }
}
