//! `cargo test --locked --profile icount -p phux-terminal --features stress --lib measure_ack_fanout -- --ignored --nocapture`
//!
//! A direct ACK round and a full actor cycle from simulated PTY ingress to
//! output mailboxes and back through the ACK mailbox. Tokio's clock is paused:
//! elapsed wall time measures service work rather than the tick/RTT budget.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "the advisory benchmark asserts delivery and reports timings"
)]

use std::time::{Duration, Instant};

use super::*;
use crate::actor::TerminalResource as _;
use crate::actor::test_support::{dummy_outbound, on_local, stop};
use crate::grid::ConsumerReference;

const WARMUP: u64 = 20;
const SAMPLES: u64 = 160;

fn register(
    actor: &mut TerminalActor,
    count: u32,
) -> Vec<(ConsumerAckRequest, mpsc::Receiver<Outbound>)> {
    (1..=count)
        .map(|id| {
            let client_id = ClientId(id);
            let (tx, rx) = dummy_outbound();
            actor
                .register_consumer(client_id, tx, 1, true)
                .expect("register");
            let sync = &actor.consumer_state(client_id).expect("state").sync;
            (
                ConsumerAckRequest {
                    client_id,
                    stream_id: sync.stream_id,
                    bootstrap_id: sync.bootstrap_id,
                    seq: 0,
                },
                rx,
            )
        })
        .collect()
}

fn direct_rounds(count: u32, rtt: Duration, jitter_micros: u64) -> Vec<Duration> {
    let mut actor = TerminalActor::new(80, 24).expect("actor").actor;
    let mut peers = register(&mut actor, count);
    let mut tick = tokio::time::interval(DEFAULT_TICK_INTERVAL);
    let mut interval = DEFAULT_TICK_INTERVAL;
    let mut timings = Vec::new();
    for round in 0..(WARMUP + SAMPLES) {
        for (ack, _) in &mut peers {
            let sync = &mut actor
                .publication
                .consumers
                .get_mut(&ack.client_id)
                .expect("registered consumer")
                .sync;
            ack.seq = sync.allocate_seq();
            sync.record_emit(ack.seq, ConsumerReference::new);
            let emit = sync.emit_instants.get_mut(&ack.seq).expect("staged emit");
            let jitter = (round * 137 + u64::from(ack.client_id.get()) * 601) % jitter_micros;
            *emit -= rtt + Duration::from_micros(jitter);
        }
        let start = Instant::now();
        for (ack, _) in &peers {
            actor.service_frame_ack(ack, &mut tick, &mut interval);
        }
        if round >= WARMUP {
            timings.push(start.elapsed());
        }
        std::hint::black_box(interval);
    }
    timings
}

#[allow(
    clippy::future_not_send,
    reason = "the production terminal actor runs on the benchmark LocalSet"
)]
async fn actor_rounds(count: u32) -> Vec<Duration> {
    let bundle = TerminalActor::new(80, 24).expect("actor");
    let mut actor = bundle.actor;
    let mut peers = register(&mut actor, count);
    let (pty, pty_rx) = mpsc::channel(1);
    actor.process.pty_rx = Some(pty_rx);
    let token = bundle.token;
    let acks = bundle
        .handle
        .terminal()
        .expect("facet")
        .consumer_ack
        .clone();
    let task = tokio::task::spawn_local(actor.run());

    let mut timings = Vec::new();
    for round in 0..(WARMUP + SAMPLES) {
        let marker = if round.is_multiple_of(2) { b"a" } else { b"b" };
        let payload = [b"\x1b[1;1H".as_slice(), marker].concat();
        let expected = crate::perf::CONSUMER_ACK_RTT.count() + u64::from(count);
        let start = Instant::now();
        pty.send(PtyEvent::Bytes {
            chunk: Bytes::from(payload),
            read_at: start,
        })
        .await
        .expect("PTY ingress");
        for (ack, output) in &mut peers {
            let frame = tokio::time::timeout(Duration::from_secs(5), output.recv())
                .await
                .expect("output deadline");
            let Some(Outbound::Frame(FrameKind::ResourceOutput { seq, .. })) = frame else {
                panic!("expected the state-sync output: {frame:?}");
            };
            assert_eq!(seq, round + 1);
            ack.seq = seq;
        }
        for (ack, _) in &peers {
            acks.send(ConsumerAckRequest {
                client_id: ack.client_id,
                stream_id: ack.stream_id,
                bootstrap_id: ack.bootstrap_id,
                seq: ack.seq,
            })
            .await
            .expect("ACK mailbox");
        }
        while crate::perf::CONSUMER_ACK_RTT.count() < expected {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "ACK round stalled"
            );
            tokio::task::yield_now().await;
        }
        if round >= WARMUP {
            timings.push(start.elapsed());
        }
    }
    stop(&token, task).await;
    timings
}

fn report(metric: &str, consumers: u32, mut timings: Vec<Duration>) {
    timings.sort_unstable();
    let mid = timings[timings.len() / 2];
    let p95 = timings[(timings.len() * 95).div_ceil(100) - 1];
    println!(
        "{metric} consumers={consumers} samples={} p50_ns={} p95_ns={}",
        timings.len(),
        mid.as_nanos(),
        p95.as_nanos(),
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
#[ignore = "advisory wall-clock benchmark"]
async fn measure_ack_fanout() {
    on_local!(async {
        for count in [1, 4, 64, 256] {
            for (rtt, jitter) in [(10, 1), (90, 40_000)] {
                report(
                    &format!("ack-round-rtt-{rtt}ms-jitter-{jitter}us"),
                    count,
                    direct_rounds(count, Duration::from_millis(rtt), jitter),
                );
            }
            report("pty-output-ack-round", count, actor_rounds(count).await);
        }
    })
    .await;
}
