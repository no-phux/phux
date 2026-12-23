//! Native capture invalidation, vanished panes, and capacity failures.

use super::*;

use crate::runtime::test_support::local;
use phux_terminal::actor::TerminalResource as _;

/// A native capture the actor invalidates mid-flight (the last shell's
/// in-place respawn, a reflow) is superseded, not refused: the pump asks
/// for the resync and republishes, and the client is never told its
/// generation was lost or disconnected.
#[tokio::test(flavor = "current_thread")]
async fn an_invalidated_native_capture_waits_for_the_resync_instead_of_failing() {
    local(async {
        let (handle, _consumer_attach_rx, mut bootstrap_rx, mut publication_rx) =
            native_attach_handle();
        let (output, _keepalive) = tokio::sync::broadcast::channel(16);
        let (resize, mut resize_rx) = ResizeSender::channel(4);
        let terminal = handle.terminal().expect("terminal facet").clone();
        let mut consumer = spawn_native_pump(terminal, &output, resize);
        let resync = |reason| ResourceOutput::Resync {
            cols: 80,
            rows: 24,
            reason,
            audience: ResyncAudience::Everyone,
            base_seq: 0,
            bytes: bytes::Bytes::new(),
        };

        output
            .send(resync(crate::resource::ResyncReason::Exit))
            .expect("pump subscribed");
        let invalidated = bootstrap_rx.recv().await.expect("exit capture request");
        invalidated
            .reply
            .send(Err(
                phux_terminal_api::native_state::NativeStateError::Resize,
            ))
            .expect("pump awaits its capture");
        let request = resync_request_from(&mut resize_rx, &mut consumer).await;
        assert_eq!(
            request.resync_for.map(|pump| pump.bootstrap_id),
            Some(two_pump_initial_generation()),
            "the pump asks for its own replacement generation"
        );
        assert!(
            !consumer.task.is_finished(),
            "the pump must outlive the invalidation"
        );

        output
            .send(resync(crate::resource::ResyncReason::Resize))
            .expect("pump subscribed");
        let capture = bootstrap_rx
            .recv()
            .await
            .expect("replacement capture request");
        let replacement = capture.bootstrap_id;
        let reply = empty_native_checkpoint(&capture);
        capture
            .reply
            .send(Ok(reply))
            .expect("pump awaits its capture");
        let publication = publication_rx.recv().await.expect("publication request");
        publication
            .reply
            .send(Ok(phux_terminal::actor::NativePublicationReply {
                interest: phux_terminal_api::actor::NativeCaptureInterest::default(),
                replay: Vec::new(),
                live: output.subscribe(),
            }))
            .expect("pump awaits its publication");

        assert_eq!(
            frames_seen(&mut consumer, 3).await,
            vec![
                Seen::Tombstone,
                Seen::Begin {
                    generation: replacement,
                    base_seq: 0,
                },
                Seen::Ready {
                    generation: replacement,
                },
            ],
            "one tombstone, then the replacement; no error frame"
        );
        assert_eq!(
            replacement,
            next_bootstrap_id(two_pump_initial_generation()),
            "the replacement follows the tombstoned generation"
        );
        assert_quiet(&mut consumer, "the resynced pump").await;
        assert!(!consumer.task.is_finished(), "the client stays attached");
        consumer.task.abort();
    })
    .await;
}

/// A pane that exits while its pump is blocked publishing a replacement
/// generation to a slow consumer ends that pump as `PaneGone`, not as a
/// connection fault: the client learns of the exit from
/// `RESOURCE_CLOSED` and keeps its connection. Hosted CI saw the old
/// mapping disconnect `a_consumer_that_falls_behind...` mid-flood.
#[tokio::test(flavor = "current_thread")]
async fn a_pane_gone_before_its_replacement_publication_is_not_a_connection_fault() {
    local(async {
        let (handle, _consumer_attach_rx, mut bootstrap_rx, mut publication_rx) =
            native_attach_handle();
        let (output, _keepalive) = tokio::sync::broadcast::channel(16);
        let (resize, _resize_rx) = ResizeSender::channel(4);
        let terminal = handle.terminal().expect("terminal facet").clone();
        let mut consumer = spawn_native_pump(terminal, &output, resize);

        output
            .send(ResourceOutput::Resync {
                cols: 80,
                rows: 24,
                reason: crate::resource::ResyncReason::Resize,
                audience: ResyncAudience::Everyone,
                base_seq: 0,
                bytes: bytes::Bytes::new(),
            })
            .expect("pump subscribed");
        let capture = bootstrap_rx.recv().await.expect("replacement capture");
        let reply = empty_native_checkpoint(&capture);
        capture.reply.send(Ok(reply)).expect("pump awaits capture");
        assert_eq!(frames_seen(&mut consumer, 3).await.len(), 3);
        // The actor exits with the request in its mailbox.
        drop(publication_rx.recv().await.expect("publication request"));

        let fault = consumer.task.await.expect("pump task");
        assert!(
            matches!(fault, Some(PumpFault::PaneGone)),
            "a gone pane must not close the client: {fault:?}"
        );
    })
    .await;
}

/// A native capacity failure on a fresh attach, or on a replacement after
/// one that succeeded, sends `CODEC_UNAVAILABLE`, publishes nothing more,
/// and closes the connection cleanly without reaping the Terminal.
async fn native_capacity_failure_closes(attempts: &[bool]) {
    let state = SharedState::new();
    let (_session, terminal) = state.with_mut(|s| s.seed_session("capacity"));
    let (handle, mut consumer_attach_rx, mut native_bootstrap_rx, mut native_publication_rx) =
        native_attach_handle();
    state.with_mut(|s| {
        s.register_resource_handle(terminal, handle, CancellationToken::new())
            .unwrap();
    });
    let client_id = state.with_mut(|s| s.clients_mut().new_client_id());
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(crate::state::DEFAULT_CLIENT_MAILBOX);
    let connection_token = CancellationToken::new();
    let mut output_pumps = JoinSet::new();
    for (attach_id, succeed) in (51..).zip(attempts.iter().copied()) {
        tokio::join!(
            attach(
                &state,
                client_id,
                attach_id,
                "capacity",
                None,
                &out_tx,
                native_profile(),
                &mut output_pumps,
                &connection_token,
                false,
            ),
            answer_native_attach(
                &mut consumer_attach_rx,
                &mut native_bootstrap_rx,
                &mut native_publication_rx,
                succeed,
            )
        );
        if succeed {
            for _ in 0..5 {
                out_rx.recv().await.expect("initial attach publication");
            }
            assert!(state.with(|s| s.attached().contains_key(&client_id)));
        }
    }
    assert!(matches!(
        out_rx.recv().await,
        Some(Outbound::FatalError {
            code: ErrorCode::CodecUnavailable,
            ..
        })
    ));
    assert!(out_rx.try_recv().is_err(), "no ATTACHED or BEGIN may leak");
    assert!(connection_token.is_cancelled());
    assert!(state.with(|s| !s.attached().contains_key(&client_id)));
    assert!(
        state.with(|s| s.registry().terminal(terminal).is_some()),
        "a failed attach must not reap canonical terminal state"
    );
    output_pumps.abort_all();
    while output_pumps.join_next().await.is_some() {}
    drop(out_tx);
    assert!(
        out_rx.recv().await.is_none(),
        "a fatal attach must close cleanly after ERROR"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn native_capacity_failure_on_a_fresh_or_replacement_attach_closes() {
    for attempts in [&[false][..], &[true, false]] {
        local(native_capacity_failure_closes(attempts)).await;
    }
}

/// A pane whose viewer slots are all full is asked again, so a ninth viewer
/// waits for a slot instead of losing its attach; any other refusal is final.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_saturated_native_capture_is_retried_until_a_real_answer() {
    use phux_terminal_api::native_state::NativeStateError;
    local(async {
        let (handle, _consumer_attach_rx, mut bootstrap_rx, _publication_rx) =
            native_attach_handle();
        let (Ok(terminal), Some(stream_id), Some(bootstrap_id)) = (
            handle.terminal().cloned(),
            StreamId::new(1),
            BootstrapId::new(1),
        ) else {
            panic!("test ids");
        };
        let wire = phux_protocol::ids::ResourceId::local(1);
        let capture = tokio::task::spawn_local(async move {
            request_full_native_checkpoint(
                &terminal,
                ClientId(9),
                &wire,
                stream_id,
                bootstrap_id,
                BootstrapLimits::default(),
            )
            .await
        });
        for answer in [
            NativeStateError::Saturated,
            NativeStateError::Saturated,
            NativeStateError::Saturated,
            NativeStateError::LimitExceeded,
        ] {
            let Some(request) = bootstrap_rx.recv().await else {
                panic!("capture stopped asking before {answer}");
            };
            assert!(request.reply.send(Err(answer)).is_ok());
        }
        assert!(matches!(
            capture.await,
            Ok(Err(ActorRequestFailure::Refused(
                NativeStateError::LimitExceeded
            )))
        ));
    })
    .await;
}

/// Answer one consumer registration on `consumer_attach_rx` as a raw stream.
async fn accept_raw_registration(
    consumer_attach_rx: &mut tokio::sync::mpsc::Receiver<
        phux_terminal::actor::ConsumerAttachRequest,
    >,
) {
    let Some(registration) = consumer_attach_rx.recv().await else {
        panic!("registration");
    };
    let reply = registration
        .reply
        .send(Ok(phux_terminal::actor::ConsumerAttachOutcome {
            tick_managed: false,
            state_sync_bootstrap: None,
            replaced_last_seq: None,
        }));
    assert!(reply.is_ok(), "registration reply");
}

/// A mid-capture resize during aggregate session `ATTACH` asks the actor again
/// instead of failing the session attach.
#[tokio::test(flavor = "current_thread")]
async fn a_resize_during_session_attach_native_capture_is_asked_again() {
    use phux_terminal_api::native_state::NativeStateError;

    local(async {
        let state = SharedState::new();
        let (_session, terminal) = state.with_mut(|s| s.seed_session("resize-attach"));
        let (handle, mut consumer_attach_rx, mut native_bootstrap_rx, mut native_publication_rx) =
            native_attach_handle();
        let output = handle.output.clone();
        let registered = state
            .with_mut(|s| s.register_resource_handle(terminal, handle, CancellationToken::new()));
        assert!(registered.is_ok(), "register the pane");
        let client_id = state.with_mut(|s| s.clients_mut().new_client_id());
        let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(crate::state::DEFAULT_CLIENT_MAILBOX);
        let connection_token = CancellationToken::new();
        let mut output_pumps = JoinSet::new();

        let answer = async {
            accept_raw_registration(&mut consumer_attach_rx).await;
            let Some(invalidated) = native_bootstrap_rx.recv().await else {
                panic!("initial native capture");
            };
            let sent = invalidated.reply.send(Err(NativeStateError::Resize));
            assert!(sent.is_ok(), "resize invalidation reply");
            let Some(retried) = native_bootstrap_rx.recv().await else {
                panic!("retried native capture after resize");
            };
            let reply = empty_native_checkpoint(&retried);
            assert!(
                retried.reply.send(Ok(reply)).is_ok(),
                "retried native capture reply"
            );
            let Some(publication) = native_publication_rx.recv().await else {
                panic!("native publication");
            };
            let sent = publication
                .reply
                .send(Ok(phux_terminal::actor::NativePublicationReply {
                    interest: phux_terminal_api::actor::NativeCaptureInterest::default(),
                    replay: Vec::new(),
                    live: output.subscribe(),
                }));
            assert!(sent.is_ok(), "native publication reply");
        };

        let attached = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                attach(
                    &state,
                    client_id,
                    61,
                    "resize-attach",
                    None,
                    &out_tx,
                    native_profile(),
                    &mut output_pumps,
                    &connection_token,
                    false,
                ),
                answer
            )
        })
        .await;
        assert!(
            attached.is_ok(),
            "session attach must retry after resize invalidation"
        );

        let mut kinds = Vec::new();
        for _ in 0..4 {
            match out_rx.recv().await {
                None => panic!("attach publication frame"),
                Some(Outbound::Frame(FrameKind::Attached { .. })) => kinds.push("ATTACHED"),
                Some(Outbound::Frame(FrameKind::BootstrapBegin { .. })) => kinds.push("BEGIN"),
                Some(Outbound::Frame(FrameKind::BootstrapReady { .. })) => kinds.push("READY"),
                Some(Outbound::Frame(FrameKind::AttachReady { .. })) => kinds.push("ATTACH_READY"),
                Some(other) => panic!("unexpected frame during resized attach: {other:?}"),
            }
        }
        assert_eq!(kinds, ["ATTACHED", "BEGIN", "READY", "ATTACH_READY"]);
        assert!(!connection_token.is_cancelled());
        assert!(state.with(|s| s.attached().contains_key(&client_id)));

        output_pumps.abort_all();
        while output_pumps.join_next().await.is_some() {}
    })
    .await;
}

/// A real refusal following a resize invalidation during session `ATTACH`
/// still closes the attach cleanly.
#[tokio::test(flavor = "current_thread")]
async fn a_refusal_after_session_attach_resize_invalidation_still_closes() {
    use phux_terminal_api::native_state::NativeStateError;

    local(async {
        let state = SharedState::new();
        let (_session, terminal) = state.with_mut(|s| s.seed_session("resize-refuse"));
        let (handle, mut consumer_attach_rx, mut native_bootstrap_rx, _native_publication_rx) =
            native_attach_handle();
        let registered = state
            .with_mut(|s| s.register_resource_handle(terminal, handle, CancellationToken::new()));
        assert!(registered.is_ok(), "register the pane");
        let client_id = state.with_mut(|s| s.clients_mut().new_client_id());
        let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(crate::state::DEFAULT_CLIENT_MAILBOX);
        let connection_token = CancellationToken::new();
        let mut output_pumps = JoinSet::new();

        let refuse = async {
            accept_raw_registration(&mut consumer_attach_rx).await;
            for refusal in [NativeStateError::Resize, NativeStateError::OutOfMemory] {
                let Some(request) = native_bootstrap_rx.recv().await else {
                    panic!("native capture request");
                };
                assert!(request.reply.send(Err(refusal)).is_ok(), "refusal reply");
            }
        };
        let attached = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                attach(
                    &state,
                    client_id,
                    62,
                    "resize-refuse",
                    None,
                    &out_tx,
                    native_profile(),
                    &mut output_pumps,
                    &connection_token,
                    false,
                ),
                refuse
            )
        })
        .await;
        assert!(
            attached.is_ok(),
            "session attach must retry after resize before stopping on refusal"
        );

        assert!(matches!(
            out_rx.recv().await,
            Some(Outbound::FatalError {
                code: ErrorCode::CodecUnavailable,
                ..
            })
        ));
        assert!(connection_token.is_cancelled());
        assert!(state.with(|s| !s.attached().contains_key(&client_id)));

        output_pumps.abort_all();
        while output_pumps.join_next().await.is_some() {}
    })
    .await;
}
