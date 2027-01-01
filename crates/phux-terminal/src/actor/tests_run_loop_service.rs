//! Scheduling work counts, not machine-load-sensitive timing ceilings.

use crate::actor::TerminalResource as _;
use futures_util::FutureExt;

use super::*;
use crate::actor::ProcessFacetRequest;
use crate::actor::test_support::{on_local, whole_snapshot};
use phux_agent_session::parent::{AgentParent, AgentParentRequest};
use tokio::sync::oneshot;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn idle_actors_do_not_consume_tick_deadlines() {
    on_local!(async {
        for count in [1, 32, 128] {
            let (ready_tx, mut ready_rx) = tokio::sync::mpsc::channel(count);
            let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
            let actors: Vec<_> = (0..count)
                .map(|_| tokio::task::spawn_local(idle_actor(ready_tx.clone(), stop_rx.clone())))
                .collect();
            drop(ready_tx);
            for _ in 0..count {
                ready_rx
                    .recv()
                    .await
                    .expect("every actor has entered its loop");
            }
            assert!(
                actors.iter().all(|actor| !actor.is_finished()),
                "all actors remain active together"
            );
            tokio::time::advance(std::time::Duration::from_secs(1)).await;
            stop_tx.send(true).expect("stop observation");
            for actor in actors {
                actor.await.expect("idle actor assertion");
            }
        }
    })
    .await;
}

async fn idle_actor(
    ready: tokio::sync::mpsc::Sender<()>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let bundle = TerminalActor::new(20, 5).expect("actor");
    let mut actor = bundle.actor;
    let mut state = actor.arm_run_loop().await;
    let started = tokio::time::Instant::now();
    {
        let run = actor.drive_run_loop(&mut state);
        tokio::pin!(run);
        assert!(futures_util::poll!(run.as_mut()).is_pending());
        ready
            .try_send(())
            .expect("ready channel holds one receipt per actor");
        tokio::select! {
            biased;
            () = run.as_mut() => panic!("idle actor unexpectedly stopped"),
            result = stop.changed() => result.expect("observation ended"),
        }
        // Even if a stop receipt wins a prior task wake, explicitly poll the
        // still-live loop after the shared advance before examining its timer.
        assert!(futures_util::poll!(run.as_mut()).is_pending());
    }
    assert!(tokio::time::Instant::now() >= started + std::time::Duration::from_secs(1));
    let unconsumed = state
        .idle_tick
        .tick()
        .now_or_never()
        .expect("the original deadline is still owed");
    assert_eq!(
        unconsumed,
        started + IDLE_POLL,
        "a quiet pane must not consume its idle tick while all actors are active"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn service_rotation_cannot_be_monopolized_by_snapshot_requests() {
    let bundle = TerminalActor::new(20, 5).expect("actor");
    let mut actor = bundle.actor;
    let facet = bundle.handle.terminal().expect("terminal");
    let mut snapshots = Vec::new();
    for _ in 0..8 {
        let (reply, replied) = oneshot::channel();
        facet
            .snapshot
            .try_send(whole_snapshot(reply))
            .expect("snapshot");
        snapshots.push(replied);
    }
    let (reply, mut process) = oneshot::channel();
    facet
        .process
        .try_send(ProcessFacetRequest { reply })
        .expect("process");
    let (reply, mut agent) = oneshot::channel();
    bundle
        .handle
        .companion::<AgentParent>()
        .expect("a Terminal hosts agents")
        .mailbox
        .try_send(AgentParentRequest::ReportStreamState { state: None, reply })
        .expect("agent mailbox");
    let mut state = actor.arm_run_loop().await;
    for _ in 0..3 {
        actor.service_pending_turn(&mut state);
    }
    assert!(snapshots[0].try_recv().is_ok());
    assert!(
        snapshots[1].try_recv().is_err(),
        "rotation visits other ready classes before snapshot again"
    );
    assert!(process.try_recv().is_ok());
    assert!(agent.try_recv().is_ok());
    actor.service_pending_turn(&mut state);
    assert!(snapshots[1].try_recv().is_ok(), "and then comes around");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn service_rotation_services_due_timers_under_request_pressure() {
    let bundle = TerminalActor::new(20, 5).expect("actor");
    let mut actor = bundle.actor;
    let mut output = bundle.handle.output.subscribe();
    let mut state = actor.arm_run_loop().await;
    actor.vt_write_for_test(b"burst");
    actor.in_output_burst = true;
    actor.service_resize_request(ResizeRequest {
        cols: 30,
        rows: 5,
        cell_px: None,
    });
    tokio::time::advance(RESIZE_SETTLES).await;
    for _ in 0..4 {
        let (reply, _replied) = oneshot::channel();
        bundle
            .handle
            .terminal()
            .expect("terminal")
            .snapshot
            .try_send(whole_snapshot(reply))
            .expect("snapshot");
    }
    actor.service_pending_turn(&mut state);
    assert!(output.try_recv().is_err(), "the first turn is a snapshot's");
    actor.service_pending_turn(&mut state);
    assert!(matches!(output.try_recv(), Ok(ResourceOutput::Resized)));
    actor.service_pending_turn(&mut state);
    assert!(
        state.idle_tick.tick().now_or_never().is_none(),
        "two due timers get their turns before a second queued snapshot"
    );
}
