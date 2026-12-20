use super::*;

// The tick runs at the floor whatever the RTT: the in-flight window
// (`phux_resource::replication::ConsumerSync::may_send`) paces sending.

/// A 400 ms ack leaves the shared cadence at the floor.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_slow_ack_keeps_the_cadence_at_the_floor() {
    let mut actor = TerminalActor::new(80, 24).expect("new").actor;
    actor.enable_tick_emit_for_test();
    let slow = ClientId(1);
    let (outbound, _output) = mpsc::channel::<Outbound>(16);
    actor
        .register_consumer(slow, outbound, 11, false)
        .expect("register");
    actor.vt_write_for_test(b"hello\r\n");
    actor.tick_emit();
    tokio::time::advance(std::time::Duration::from_millis(400)).await;
    assert!(actor.on_frame_ack_for_test(slow, 1), "an RTT sample");
    assert_eq!(actor.adaptive_tick_interval_for_test(), MIN_TICK_INTERVAL);
}

/// A full window holds the next delta until an ack frees it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_full_window_holds_deltas_until_acked() {
    let mut actor = TerminalActor::new(80, 24).expect("new").actor;
    actor.enable_tick_emit_for_test();
    let client = ClientId(1);
    let (outbound, mut output) = mpsc::channel::<Outbound>(1024);
    actor
        .register_consumer(client, outbound, 11, false)
        .expect("register");
    let mut emitted = 0u64;
    for i in 0..400u32 {
        // A full new screen each tick: about 2 KB per delta.
        let letter = char::from_u32(u32::from(b'a') + i % 26).expect("letter");
        let row = format!("{}\r\n", letter.to_string().repeat(79));
        actor.vt_write_for_test(format!("\x1b[H{}", row.repeat(23)).as_bytes());
        actor.tick_emit();
    }
    while output.try_recv().is_ok() {
        emitted += 1;
    }
    let sync = &actor.consumer_state(client).expect("consumer").sync;
    assert!(!sync.may_send() && sync.behind, "window full, delta owed");
    assert!(emitted < 400, "held deltas were not sent: {emitted}");
    actor.on_frame_ack_for_test(client, emitted);
    actor.tick_emit();
    assert!(output.try_recv().is_ok(), "an ack frees the window");
}
