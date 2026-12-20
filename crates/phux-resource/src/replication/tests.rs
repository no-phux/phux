use std::time::Duration;

use phux_protocol::ids::{BootstrapId, StreamId};

use super::{AckRejection, ConsumerSync, MAX_EMIT_INSTANTS, RttEstimator};

/// The reference is a counter: the version of state the consumer holds.
fn consumer(next_seq: u64) -> ConsumerSync<u32> {
    ConsumerSync::new(stream(1), bootstrap(1), next_seq, 0)
}

fn stream(id: u64) -> StreamId {
    StreamId::new(id).expect("stream id")
}

fn bootstrap(id: u64) -> BootstrapId {
    BootstrapId::new(id).expect("bootstrap id")
}

/// Ship one frame.
fn emit(sync: &mut ConsumerSync<u32>) {
    let seq = sync.allocate_seq();
    sync.record_emit(seq, 1000);
}

#[test]
fn generation_must_match_stream_and_bootstrap() {
    let sync = consumer(1);
    assert!(sync.matches_generation(stream(1), bootstrap(1)));
    assert!(!sync.matches_generation(stream(2), bootstrap(1)));
    assert!(!sync.matches_generation(stream(1), bootstrap(2)));
}

#[test]
fn allocate_seq_is_sequential_and_wraps() {
    let mut sync = consumer(1);
    assert_eq!(sync.allocate_seq(), 1);
    assert_eq!(sync.allocate_seq(), 2);
    assert_eq!(sync.next_seq, 3);
    let mut last = consumer(u64::MAX);
    assert_eq!(last.allocate_seq(), u64::MAX);
    assert_eq!(last.next_seq, 0);
}

#[test]
fn acks_advance_monotonically_and_rejections_change_nothing() {
    let mut sync = consumer(1);
    for _ in 0..3 {
        emit(&mut sync);
    }
    assert!(sync.ack(2).is_ok());
    assert_eq!(sync.last_acked_seq, 2);

    let in_flight = sync.emit_instants.len();
    assert_eq!(
        sync.ack(2),
        Err(AckRejection::Stale { last_acked_seq: 2 }),
        "duplicate"
    );
    assert_eq!(
        sync.ack(1),
        Err(AckRejection::Stale { last_acked_seq: 2 }),
        "older"
    );
    assert_eq!(
        sync.ack(4),
        Err(AckRejection::BeyondEmitted { next_seq: 4 }),
        "never emitted"
    );
    assert_eq!(sync.last_acked_seq, 2);
    assert_eq!(sync.emit_instants.len(), in_flight);

    assert!(sync.ack(3).is_ok());
    assert_eq!(sync.last_acked_seq, 3);
}

#[test]
fn zero_is_never_acked() {
    let sync = consumer(1);
    assert_eq!(
        sync.admit_ack(0),
        Err(AckRejection::Stale { last_acked_seq: 0 })
    );
}

#[tokio::test(start_paused = true)]
async fn ack_samples_rtt_from_newest_covered_emit() {
    let mut sync = consumer(1);
    emit(&mut sync);
    tokio::time::advance(Duration::from_millis(30)).await;
    emit(&mut sync);
    tokio::time::advance(Duration::from_millis(10)).await;
    emit(&mut sync);

    assert_eq!(sync.ack(2), Ok(Some(Duration::from_millis(10))));
    assert_eq!(sync.rtt.smoothed(), Some(Duration::from_millis(10)));
    assert_eq!(
        sync.emit_instants.keys().copied().collect::<Vec<_>>(),
        vec![3],
        "covered instants are pruned, in-flight ones kept",
    );
}

#[test]
fn ack_without_a_covered_emit_folds_no_sample() {
    // The bootstrap cut starts at 5; seqs below it were never timed here.
    let mut sync = consumer(5);
    emit(&mut sync);
    assert_eq!(sync.ack(4), Ok(None));
    assert_eq!(sync.last_acked_seq, 4);
    assert!(sync.rtt.smoothed().is_none());
    assert_eq!(sync.emit_instants.len(), 1, "seq 5 is still in flight");
}

#[test]
fn emit_instants_are_capped_keeping_the_newest() {
    let mut sync = consumer(1);
    let extra = 64;
    for _ in 0..(MAX_EMIT_INSTANTS + extra) {
        emit(&mut sync);
    }
    assert_eq!(sync.emit_instants.len(), MAX_EMIT_INSTANTS);
    assert_eq!(
        sync.emit_instants.keys().next().copied(),
        Some(u64::try_from(extra).expect("small") + 1),
    );
}

#[test]
fn turn_flags_track_initial_walk_and_backpressure() {
    let mut sync = consumer(1);
    sync.begin_turn();
    assert!(!sync.needs_initial_emit);
    assert!(!sync.must_walk_when_clean());

    sync.mark_behind();
    assert!(sync.must_walk_when_clean());
    sync.begin_turn();
    assert!(
        sync.must_walk_when_clean(),
        "a turn alone does not serve it"
    );
    sync.mark_served();
    assert!(!sync.must_walk_when_clean());
}

#[test]
fn rtt_estimator_seeds_then_blends() {
    let mut est = RttEstimator::default();
    assert_eq!(est.smoothed(), None);

    est.observe(Duration::from_millis(100));
    assert_eq!(est.smoothed(), Some(Duration::from_millis(100)));
    est.observe(Duration::from_millis(300));
    let srtt = est.smoothed().expect("srtt");
    assert!(
        srtt > Duration::from_millis(100) && srtt < Duration::from_millis(150),
        "{srtt:?}"
    );
}

#[test]
fn the_window_holds_deltas_past_two_bandwidth_delay_products() {
    let mut sync = ConsumerSync::new(stream(1), bootstrap(1), 1, 0u32);
    // Before any sample: one delta always, then up to the floor.
    assert!(sync.may_send());
    for _ in 0..65 {
        emit(&mut sync);
    }
    assert_eq!(sync.in_flight(), 65_000);
    assert!(sync.may_send(), "65000 bytes is under the 64 KiB floor");
    emit(&mut sync);
    assert!(!sync.may_send());
    // Acking all of it empties the window whatever the rate.
    assert!(sync.ack(66).is_ok());
    assert_eq!((sync.in_flight(), sync.delivered), (0, 66_000));
    assert!(sync.may_send());
    assert!(sync.min_rtt.is_some() && sync.delivery_rate > 0);
}
