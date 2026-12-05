use super::*;
use crate::daemon::budget::{Budget, MAX_BATCHES};

fn batch(pane: u32, key: &str, budget: &Budget) -> Batch {
    Batch {
        pane,
        win: Some(i64::from(pane)),
        events: [Event::Key(key.into())].into(),
        _permits: vec![budget.reserve(key.len()).unwrap()],
    }
}

fn start(q: &mut Delivery, pane: u32, key: &str) {
    assert_eq!(q.next(), Some(Action::Select(i64::from(pane))));
    assert_eq!(q.next(), None); // delayed selection cannot release any input
    q.response(true);
    assert_eq!(q.next(), Some(Action::Send(pane, Event::Key(key.into()))));
    q.response(true); // nvim_input means queued only
}

fn arm(q: &mut Delivery) -> u64 {
    let Some(Action::Fence(sequence)) = q.next() else {
        panic!("expected fence")
    };
    sequence
}

#[test]
fn delayed_selection_and_aba_wait_for_real_safe_state() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    for p in [1, 2, 1] {
        q.push(batch(p, "x", &budget));
    }
    for p in [1, 2, 1] {
        start(&mut q, p, "x");
        let sequence = arm(&mut q);
        q.response(true);
        assert_eq!(q.next(), None); // arming ACK is not processing
        q.fenced(sequence);
    }
    assert_eq!(q.next(), None);
}

#[test]
fn owner_mapping_suffix_can_bypass_queued_peer_without_selecting_it() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "j", &budget));
    start(&mut q, 1, "j");
    let old = arm(&mut q); // deferred Lua fence blocked by mapping prefix
    q.push(batch(2, "peer", &budget));
    q.push(batch(1, "k", &budget));
    assert!(q.has_continuation());
    assert_eq!(q.continuation(), Some((1, "k".into())));
    q.fenced(old); // even a late old SafeState cannot release peer input
    q.response(true);
    let fresh = arm(&mut q);
    assert!(fresh > old);
    q.response(true);
    q.fenced(old);
    assert_eq!(q.next(), None);
    q.fenced(fresh);
    start(&mut q, 2, "peer");
}

#[test]
fn safe_state_before_arm_reply_and_late_generations_are_safe() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "x", &budget));
    q.push(batch(2, "y", &budget));
    start(&mut q, 1, "x");
    let sequence = arm(&mut q);
    q.fenced(sequence);
    assert_eq!(q.next(), None);
    q.response(true);
    start(&mut q, 2, "y");
    let newer = arm(&mut q);
    q.response(true);
    q.fenced(sequence);
    assert_eq!(q.next(), None);
    q.fenced(newer);
    assert_eq!(q.next(), None);
}

#[test]
fn failed_selection_refuses_instead_of_falling_through() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "x", &budget));
    q.push(batch(2, "y", &budget));
    assert_eq!(q.next(), Some(Action::Select(1)));
    assert!(matches!(q.response(false), Some(Action::Refused(1, _))));
    start(&mut q, 2, "y");
    let sequence = arm(&mut q);
    q.response(true);
    q.fenced(sequence);
    assert_eq!(q.next(), None);
}

#[test]
fn partial_handler_failure_and_fence_failure_cannot_release_a_peer() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "x", &budget));
    q.push(batch(2, "y", &budget));
    assert_eq!(q.next(), Some(Action::Select(1)));
    q.response(true);
    assert!(matches!(q.next(), Some(Action::Send(1, _))));
    assert!(matches!(q.response(false), Some(Action::Refused(1, _))));
    let seq = arm(&mut q);
    q.response(true);
    assert_eq!(q.next(), None);
    q.fenced(seq);
    start(&mut q, 2, "y");
    arm(&mut q);
    assert!(matches!(q.response(false), Some(Action::Stop(_))));
    assert_eq!(q.next(), None);
}

#[test]
fn retired_continuations_hold_admission_until_the_last_generation_fences() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "j", &budget));
    start(&mut q, 1, "j");
    arm(&mut q);
    for _ in 1..MAX_BATCHES {
        q.push(batch(1, "k", &budget));
    }
    while q.has_continuation() {
        assert!(q.continuation().is_some());
    }
    // Nothing released when input was merely submitted; reservation count is
    // still MAX_BATCHES despite empty pending queue and a stalled fence.
    assert!(matches!(budget.reserve(1), Err(true)));
    q.cancel();
}

#[test]
fn a_continuation_frames_paste_tail_keeps_its_original_position_behind_the_peer() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "j", &budget));
    start(&mut q, 1, "j");
    arm(&mut q);
    q.push(batch(2, "peer", &budget));
    let mut suffix = batch(1, "k", &budget);
    suffix.events.push_back(Event::Paste("tail".into(), 1));
    q.push(suffix);
    assert_eq!(q.continuation(), Some((1, "k".into())));
    q.response(true);
    let fresh = arm(&mut q);
    q.response(true);
    q.fenced(fresh);
    start(&mut q, 2, "peer");
    let peer = arm(&mut q);
    q.response(true);
    q.fenced(peer);
    assert_eq!(q.next(), Some(Action::Select(1)));
    q.response(true);
    assert_eq!(
        q.next(),
        Some(Action::Send(1, Event::Paste("tail".into(), 1)))
    );
}

#[test]
fn owner_continuation_never_overtakes_its_own_paste() {
    let budget = Budget::default();
    for active_tail in [false, true] {
        let mut q = Delivery::default();
        let mut first = batch(1, "j", &budget);
        if active_tail {
            first.events.push_back(Event::Paste("paste".into(), 1));
        }
        q.push(first);
        start(&mut q, 1, "j");
        arm(&mut q);
        q.push(batch(2, "peer", &budget));
        if !active_tail {
            let mut paste = batch(1, "", &budget);
            paste.events = [Event::Paste("paste".into(), 1)].into();
            q.push(paste);
        }
        q.push(batch(1, "k", &budget));
        assert!(!q.has_continuation());
        assert_eq!(q.continuation(), None);
        q.cancel();
    }
}

#[test]
fn one_fixed_progress_deadline_survives_repeated_owner_continuations() {
    let budget = Budget::default();
    let mut q = Delivery::default();
    q.push(batch(1, "j", &budget));
    start(&mut q, 1, "j");
    arm(&mut q);
    let began = q.started.unwrap();
    q.push(batch(1, "k", &budget));
    q.continuation();
    assert!(!q.expired(began + PROGRESS_TIMEOUT - Duration::from_millis(1)));
    assert!(q.expired(began + PROGRESS_TIMEOUT));
    q.cancel();
    assert!(!q.expired(Instant::now()));
}
