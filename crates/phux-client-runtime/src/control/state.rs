//! Shared bookkeeping and event queue maintenance.

use super::{
    CLIPBOARD_QUEUE_BYTES, CommandResult, ControlPlane, EVENT_QUEUE_CAP, ErrorCode, Event, Pending,
    Status,
};

impl ControlPlane {
    /// Begin following native conversations after an inventory-only connection
    /// becomes a working client. Repeated calls do not repeat the catalog read.
    pub fn watch_agent_sessions(&mut self) {
        if self.options.subscribe_agent_sessions {
            return;
        }
        self.options.subscribe_agent_sessions = true;
        if self.handshake_ready {
            self.queue_refresh_topology();
        }
    }

    pub(super) fn fail_pending_spawns(&mut self) {
        self.fail_matching(
            "server restarted before the spawn was confirmed; check its panes before retrying",
            |pending| matches!(pending, Pending::Spawn { .. }),
        );
    }

    /// A once-only spawn's receipt was correlated to the socket that just
    /// dropped, so it can never arrive. Report it unknown now rather than at
    /// the next dial; it is never resent. Replayable spawns keep waiting for
    /// the reconnect that resends them under their idempotency key.
    pub(super) fn strand_once_only_spawns(&mut self, message: &str) {
        self.fail_matching(message, |pending| {
            matches!(pending, Pending::Spawn { replay: None, .. })
        });
    }

    /// Both partial disconnects and final shutdown report the same outcome
    /// for a given request. Keep replayable work out of the failure path.
    pub(super) fn fail_matching(&mut self, message: &str, select: impl Fn(&Pending) -> bool) {
        let ids: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(&id, p)| select(p).then_some(id))
            .collect();
        for id in ids {
            if let Some(pending) = self.pending.remove(&id) {
                self.fail_request(id, pending, message);
            }
        }
    }

    /// Resolve every outstanding correlation as failed: the socket that
    /// carried it is gone. Topology refreshes drop silently, as a fresh
    /// `ATTACHED` is on its way.
    pub(super) fn fail_pending(&mut self, message: &str, retry_spawns: bool) {
        let pending: Vec<_> = self.pending.drain().collect();
        for (request_id, mut pending) in pending {
            if retry_spawns
                && let Pending::Spawn {
                    replay: Some(_),
                    needs_replay,
                } = &mut pending
            {
                *needs_replay = true;
                self.pending.insert(request_id, pending);
            } else {
                self.fail_request(request_id, pending, message);
            }
        }
    }

    fn fail_request(&mut self, request_id: u32, pending: Pending, message: &str) {
        match pending {
            Pending::Spawn { .. } => {
                self.publish_spawn_outcome(
                    request_id,
                    super::TerminalCreationOutcome::Unknown {
                        message: message.to_owned(),
                    },
                );
            }
            Pending::AttachTerminal(terminal_id) => {
                self.push_event(Event::TerminalAttached {
                    request_id,
                    terminal_id,
                    error: Some(message.to_owned()),
                });
            }
            Pending::DetachTerminal { terminal_id, .. } => {
                self.push_event(Event::TerminalDetached {
                    request_id,
                    terminal_id,
                    error: Some(message.to_owned()),
                });
            }
            Pending::Kill(terminal_id) => {
                self.push_event(Event::TerminalKilled {
                    request_id,
                    terminal_id,
                    error: Some(message.to_owned()),
                });
            }
            Pending::Close => {
                self.push_event(Event::TerminalsClosed {
                    request_id,
                    error: Some(format!("outcome unknown: {message}")),
                });
            }
            Pending::NativeAgent {
                agent_session_id,
                operation_id,
            } => {
                // The daemon may have dispatched before the reply was lost.
                // Never turn a socket failure into a second model prompt.
                self.push_event(Event::NativeAgentResult {
                    agent_session_id,
                    operation_id,
                    disposition: phux_protocol::native_agent::NativeDisposition::Unknown,
                    detail: Some(message.to_owned()),
                });
            }
            // A catalog read that never came back promised nothing; a
            // launch that never came back may have started an agent. Both
            // are Unknown to the caller and neither is replayed.
            Pending::NativeListIntegrations | Pending::NativeLaunchIntegration => {
                self.push_event(Event::CommandResult {
                    request_id,
                    result: CommandResult::Error {
                        code: ErrorCode::InputDeliveryUnknown,
                        message: message.to_owned(),
                    },
                });
            }
            // Refreshes and agent subscriptions need no receipt: the next
            // attach reads and subscribes again. Durable uploads retain
            // their id and acknowledged offset for the next connection;
            // transcribe correlations were resolved by
            // `reset_extension_correlations`.
            Pending::RefreshTopology
            | Pending::OrgPage(_)
            | Pending::OrgArrangement(_)
            | Pending::PutFile(_)
            | Pending::Transcribe(_)
            | Pending::Checkout(_)
            | Pending::Call(_)
            | Pending::AgentSubscription(_)
            | Pending::CurrentQuestion(_)
            | Pending::AgentRelease => {}
            Pending::Extension => {
                self.push_event(Event::CommandResult {
                    request_id,
                    result: CommandResult::Error {
                        code: ErrorCode::InvalidCommand,
                        message: message.to_owned(),
                    },
                });
            }
        }
    }

    /// Reissue only keyed spawns. A lost reply says nothing about whether the
    /// server ran the operation; its dedupe record makes this repeat safe.
    pub(super) fn replay_pending_spawns(&mut self) {
        let mut requests: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(id, pending)| {
                if let Pending::Spawn {
                    replay: Some(frame),
                    needs_replay: true,
                } = pending
                {
                    Some((*id, frame.clone()))
                } else {
                    None
                }
            })
            .collect();
        requests.sort_unstable_by_key(|(id, _)| *id);
        for (request_id, frame) in requests {
            self.queue_frame(&frame);
            if let Some(Pending::Spawn { needs_replay, .. }) = self.pending.get_mut(&request_id) {
                *needs_replay = false;
            }
        }
    }

    /// Whether a correlated reply belongs to the live inventory request.
    pub(crate) fn expects_topology_reply(&self, request_id: u32) -> bool {
        matches!(
            self.pending.get(&request_id),
            Some(Pending::RefreshTopology)
        )
    }

    // ----- small helpers -----------------------------------------------

    pub(super) fn set_status(&mut self, status: Status) {
        if status.is_terminal() {
            self.clipboard_focus = None;
        }
        if status != Status::Attached {
            // Clipboard requests expire with the connection, unlike durable
            // replies. Never deliver an undrained write after reconnect/close.
            self.events
                .retain(|event| !matches!(event, Event::ClipboardWrite { .. }));
            self.clipboard_event_bytes = 0;
        }
        if self.status == status {
            return;
        }
        self.status = status;
        self.push_event(Event::StatusChanged(status));
    }

    /// Test seam: the pump's quiet probe waits until the session is attached,
    /// and opening a connection always passes through `Connecting` first.
    #[cfg(test)]
    pub(crate) fn set_status_for_test(&mut self, status: Status) {
        self.set_status(status);
    }

    /// Supply the driver's exact monotonic observation before semantic work.
    /// Regressing observations cannot reopen an expired retry horizon.
    pub fn observe_time(&mut self, now: std::time::Instant) {
        self.observed_time = self.observed_time.max(now);
    }

    /// The last supplied observation; this never reads a platform clock.
    #[must_use]
    pub const fn observed_time(&self) -> std::time::Instant {
        self.observed_time
    }

    pub(super) fn now_ms(&self) -> u64 {
        u64::try_from(
            self.observed_time
                .saturating_duration_since(self.clock_origin)
                .as_millis(),
        )
        .unwrap_or(u64::MAX)
    }

    pub(super) fn next_delivery_id(&mut self) -> u64 {
        let id = self.input_delivery_seq.max(1);
        self.input_delivery_seq = id.wrapping_add(1).max(1);
        id
    }

    pub(super) fn push_event(&mut self, event: Event) {
        let clipboard_bytes = match &event {
            Event::ClipboardWrite { text, .. } => text.0.capacity(),
            _ => 0,
        };
        // The engine admits at most 1 MiB, but typed embedders can supply
        // their own effects. Never retain an allocation over the queue cap.
        if clipboard_bytes > CLIPBOARD_QUEUE_BYTES {
            self.events_dropped = self.events_dropped.saturating_add(1);
            return;
        }
        if self.events.len() >= EVENT_QUEUE_CAP
            || self.clipboard_event_bytes + clipboard_bytes > CLIPBOARD_QUEUE_BYTES
        {
            let queued = self.events.len();
            self.events.retain(Event::is_lossless);
            self.clipboard_event_bytes = 0;
            // Every droppable event before the newest connection boundary is
            // gone, and what remains is correlated by id, not by position, so
            // older boundaries separate nothing and would grow without bound
            // across a long reconnect loop nobody drains.
            let newest = self
                .events
                .iter()
                .rposition(|event| matches!(event, Event::ConnectionOpened { .. }));
            let mut index = 0;
            self.events.retain(|event| {
                let keep =
                    !matches!(event, Event::ConnectionOpened { .. }) || Some(index) == newest;
                index += 1;
                keep
            });
            self.events_dropped = self
                .events_dropped
                .saturating_add(queued - self.events.len());
            self.events.push(Event::TopologyChanged);
            if self.handshake_ready {
                self.recover_roster();
            }
        }
        self.clipboard_event_bytes += clipboard_bytes;
        self.events.push(event);
    }
}

#[cfg(test)]
mod tests {
    use phux_client_core::engine::ClipboardText;
    use phux_protocol::ResourceId;

    use super::*;
    use crate::control::ControlOptions;

    #[test]
    fn lost_transcriptions_settle_once_even_across_reconnect() {
        use crate::control::TranscribeOutcome;
        let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
        plane.pending.insert(1, Pending::Transcribe(41));
        plane.pending.insert(2, Pending::Transcribe(42));
        plane.connection_lost(None);
        let mut receipts = plane.take_transcribe_receipts();
        receipts.sort_by_key(|r| r.request_id);
        assert_eq!(receipts.len(), 2);
        for (receipt, ids) in receipts.iter().zip([(1, 41), (2, 42)]) {
            assert_eq!((receipt.request_id, receipt.transfer_id), ids);
            assert_eq!(receipt.outcome, TranscribeOutcome::Unknown);
            assert!(!receipt.pasted && receipt.text.is_none());
        }
        plane.connection_opened();
        assert!(plane.take_transcribe_receipts().is_empty());
    }

    #[test]
    fn undrained_clipboard_payloads_are_byte_bounded_and_drain_resets_the_budget() {
        let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
        for _ in 0..6 {
            plane.push_event(Event::ClipboardWrite {
                terminal_id: ResourceId::local(7),
                text: ClipboardText("x".repeat(1024 * 1024)),
            });
        }
        let flooded = plane.take_observation();
        assert!(
            flooded.events_dropped,
            "byte cap trips before the event-count cap"
        );
        let payload_bytes: usize = flooded
            .events
            .iter()
            .filter_map(|event| match event {
                Event::ClipboardWrite { text, .. } => Some(text.0.capacity()),
                _ => None,
            })
            .sum();
        assert!(payload_bytes > 0 && payload_bytes <= CLIPBOARD_QUEUE_BYTES);
        plane.push_event(Event::ClipboardWrite {
            terminal_id: ResourceId::local(7),
            text: ClipboardText("next".into()),
        });
        let after_drain = plane.take_observation();
        assert!(!after_drain.events_dropped);
        assert_eq!(after_drain.events.len(), 1);
    }

    #[test]
    fn clipboard_budget_counts_allocation_capacity_not_just_text_length() {
        let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
        let mut text = String::with_capacity(CLIPBOARD_QUEUE_BYTES + 1);
        text.push('x');
        plane.push_event(Event::ClipboardWrite {
            terminal_id: ResourceId::local(7),
            text: ClipboardText(text),
        });
        let dropped = plane.take_observation();
        assert!(dropped.events_dropped);
        assert!(dropped.events.is_empty());
    }

    #[cfg(feature = "engine")]
    #[test]
    fn a_document_wake_survives_the_queue_cap_and_a_dead_one_does_not_drain() {
        let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
        let live = ResourceId::local(8);
        let retired = ResourceId::local(9);
        for id in [&live, &retired] {
            let generation = plane.publication.publish_document(std::sync::Arc::new(
                crate::control::DocumentPublication {
                    resource_id: id.clone(),
                    kind: phux_protocol::ResourceKind::PixelSurface,
                    seq: 1,
                    bytes: b"png".to_vec(),
                    content_type: None,
                },
            ));
            plane.note_document(id.clone(), generation);
        }
        plane.publication.remove(&retired);
        for _ in 0..=EVENT_QUEUE_CAP {
            plane.push_event(Event::Bell {
                terminal_id: ResourceId::local(7),
            });
        }
        let flooded = plane.take_observation();
        assert!(flooded.events_dropped, "the cap trimmed the queue");
        let wakes: Vec<_> = flooded
            .events
            .iter()
            .filter_map(|event| match event {
                Event::DocumentPublished {
                    resource_id,
                    generation,
                } => Some((resource_id.clone(), *generation)),
                _ => None,
            })
            .collect();
        assert_eq!(wakes, [(live, 1)], "the retired slot's wake is dropped");
    }
}
