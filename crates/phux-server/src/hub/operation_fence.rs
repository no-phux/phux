//! The hub's incarnation fence and actor correlation for keyed operations it
//! forwards to one satellite (`docs/protocol.md`).
//!
//! A satellite's dedupe record dies with its process (a changed
//! `HELLO_OK.server_id`), which a consumer behind the hub cannot see. The
//! hub records the incarnation each operation id was forwarded to and
//! answers a retry across a restart with `INCARNATION_CHANGED`. The record
//! also names the consumer that sent the operation and the satellite
//! terminals it targets, for re-stamped events: a satellite may attribute an
//! event to a forwarded operation only on a terminal that operation named.
//! Bounded like the dedupe record (ten-minute horizon, entry cap; full
//! refuses rather than evicts) and shared across the link's reconnects.

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn key(value: u64) -> OperationKey {
        let mut bytes = [0; 16];
        bytes[8..].copy_from_slice(&value.to_be_bytes());
        OperationKey::new(OperationDomain::Signal, bytes)
    }

    const A: Incarnation = Some([1; 16]);
    const B: Incarnation = Some([2; 16]);

    #[test]
    fn a_retry_within_one_incarnation_forwards_and_across_a_restart_does_not() {
        let fence = OperationFence::default();
        let admit = |value, incarnation, client| {
            fence.admit(
                key(value),
                incarnation,
                ClientId(client),
                vec![1],
                Instant::now(),
            )
        };
        assert_eq!(admit(1, A, 7), FenceVerdict::Forward);
        // A retry to the same satellite process is the satellite's to dedupe.
        assert_eq!(admit(1, A, 8), FenceVerdict::Forward);
        assert_eq!(admit(1, B, 8), FenceVerdict::IncarnationChanged);
        // A new id is new to the new incarnation too.
        assert_eq!(admit(2, B, 8), FenceVerdict::Forward);
    }

    #[test]
    fn the_newest_sender_owns_the_events_still_to_come() {
        let fence = OperationFence::default();
        let now = Instant::now();
        let id = IdempotencyKey::new([9; 16]).expect("non-zero");
        let key = OperationKey::new(OperationDomain::Signal, [9; 16]);
        assert_eq!(fence.event_operation(&id, 5), EventOperation::Unknown);
        fence.admit(key, A, ClientId(3), vec![5], now);
        assert_eq!(
            fence.event_operation(&id, 5),
            EventOperation::Forwarded(ClientId(3))
        );
        fence.admit(key, A, ClientId(4), vec![5], now);
        assert_eq!(
            fence.event_operation(&id, 5),
            EventOperation::Forwarded(ClientId(4))
        );
    }

    /// A satellite cannot attribute an event on one of its terminals to an
    /// operation a hub consumer sent for another: the id is misattributed,
    /// in either dedupe domain.
    #[test]
    fn a_forwarded_id_names_only_the_terminals_it_targeted() {
        let fence = OperationFence::default();
        let now = Instant::now();
        let signal = Command::SignalTerminal {
            terminal_id: phux_protocol::ids::ResourceId::local(5),
            signal: phux_protocol::wire::frame::TerminalSignal::Interrupt,
            operation_id: IdempotencyKey::new([1; 16]),
        };
        let batch = Command::KillResources {
            ids: vec![
                phux_protocol::ids::ResourceId::local(6),
                phux_protocol::ids::ResourceId::local(7),
            ],
            operation_id: IdempotencyKey::new([2; 16]),
        };
        let apply = Command::ApplyInput {
            operation_id: phux_protocol::InputOperationId::new([3; 16]).expect("non-zero"),
            terminal_id: phux_protocol::ids::ResourceId::local(8),
            events: Vec::new(),
            quiet_ms: None,
        };
        for command in [&signal, &batch, &apply] {
            let key = fenced_key(command).expect("keyed");
            fence.admit(key, A, ClientId(9), fenced_terminals(command), now);
        }
        let id = |byte: u8| IdempotencyKey::new([byte; 16]).expect("non-zero");
        let forwarded = EventOperation::Forwarded(ClientId(9));
        for (byte, terminal, expected) in [
            (1, 5, forwarded),
            (1, 6, EventOperation::Misattributed),
            (2, 7, forwarded),
            (2, 5, EventOperation::Misattributed),
            (3, 5, EventOperation::Misattributed),
            (3, 8, forwarded),
        ] {
            assert_eq!(fence.event_operation(&id(byte), terminal), expected);
        }
    }

    #[test]
    fn the_fence_is_bounded_and_shares_the_dedupe_horizon() {
        let mut store = FenceStore::default();
        let start = Instant::now();
        for value in 0..u64::try_from(DEDUPE_MAX_ENTRIES).expect("fits") {
            assert_eq!(
                store.admit(key(value), A, ClientId(1), Vec::new(), start),
                FenceVerdict::Forward
            );
        }
        let extra = u64::try_from(DEDUPE_MAX_ENTRIES).expect("fits");
        assert_eq!(
            store.admit(key(extra), A, ClientId(1), Vec::new(), start),
            FenceVerdict::Full,
            "a full fence refuses a new id instead of evicting a live one"
        );
        let inside = start
            + DEDUPE_RETENTION
                .checked_sub(Duration::from_secs(1))
                .expect("retention exceeds one second");
        assert_eq!(
            store.admit(key(0), B, ClientId(1), Vec::new(), inside),
            FenceVerdict::IncarnationChanged,
            "inside the horizon the old incarnation still fences"
        );
        let past = start + DEDUPE_RETENTION;
        assert_eq!(
            store.admit(key(0), B, ClientId(1), Vec::new(), past),
            FenceVerdict::Forward,
            "past the horizon the id is unknown, as it is to the dedupe record"
        );
    }

    #[test]
    fn apply_input_and_supervisory_keys_are_fenced_in_their_own_domains() {
        let op = phux_protocol::InputOperationId::new([5; 16]).expect("non-zero");
        let apply = Command::ApplyInput {
            operation_id: op,
            terminal_id: phux_protocol::ids::ResourceId::local(1),
            events: Vec::new(),
            quiet_ms: None,
        };
        let kill = Command::KillResource {
            terminal_id: phux_protocol::ids::ResourceId::local(1),
            operation_id: IdempotencyKey::new([5; 16]),
        };
        let unkeyed = Command::KillResource {
            terminal_id: phux_protocol::ids::ResourceId::local(1),
            operation_id: None,
        };
        assert_ne!(fenced_key(&apply), fenced_key(&kill));
        assert!(fenced_key(&apply).is_some() && fenced_key(&kill).is_some());
        assert_eq!(fenced_key(&unkeyed), None);
    }
}
