//! Typed input a dropped connection may have lost (`HELLO_OK.TYPED_STREAM`).
//!
//! `INPUT_KEY` and `INPUT_PASTE` carry no id and get no reply, so keys in
//! flight when a slow link's liveness probe gave up used to vanish. Each
//! typed frame is now kept until a probe written after it is answered: the
//! server answers `PING` in the read loop that dispatched the frame, so the
//! `PONG` proves it arrived. After a drop the next `HELLO` names the old
//! connection's token, and the server answers how many of its typed frames
//! it took, fencing it so none lands later. The rest go once, in order, ahead
//! of anything typed to their terminal since, and only to the same server
//! incarnation. Anything that can't go is reported in
//! [`Event::TypedInputLost`], never replayed. A server that issues no token
//! keeps today's behaviour: nothing is kept.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::{ControlPlane, Event, FrameKind, ResourceId, commands::OutboundFrame, encode};

/// Most bytes of unconfirmed typed frames one connection keeps; past it the
/// oldest go, and a resume that needs them reports them lost.
const KEEP_BYTES: usize = 1024 * 1024;
/// Longest drop after which keys are still resent rather than reported.
const RESEND_WITHIN: Duration = Duration::from_secs(30);
/// How long resent keys wait for their terminal to take input again.
const WAIT_FOR_TERMINAL: Duration = Duration::from_secs(10);

/// Said when the server can't say the keys arrived.
pub(super) const MAY_NOT_HAVE_ARRIVED: &str =
    "Keys typed as the link dropped may not have reached the pane.";
/// Said when the server said they didn't and they couldn't be resent.
pub(super) const DID_NOT_ARRIVE: &str = "Keys typed as the link dropped didn't reach the pane.";

#[derive(Debug, Default)]
pub(super) struct TypedInput {
    live: Option<Stream>,
    /// Typed frames sent on this connection before its `HELLO_OK`: counted
    /// by the server, never kept here.
    early: u64,
    dropped: Option<(Stream, Instant)>,
    /// Send in wire order. A newer resume can prepend frames with a later deadline.
    resend: VecDeque<(Instant, Typed)>,
    resend_server: Vec<u8>,
    resend_by: Option<Instant>,
}

#[derive(Debug)]
struct Stream {
    token: [u8; 16],
    server: Vec<u8>,
    /// Wire count includes private pastes, whose contents are never kept.
    sent: u64,
    kept: VecDeque<(u64, Typed)>,
    /// A resume below this count needs an evicted or confirmed frame.
    floor: u64,
    kept_bytes: usize,
    /// `sent` when the probe in flight went out.
    probe: Option<u64>,
}

#[derive(Debug, Clone)]
pub(super) struct Typed {
    terminal: ResourceId,
    bytes: Vec<u8>,
}

impl Typed {
    pub(super) const fn bytes_len(&self) -> usize {
        self.bytes.len()
    }
}

impl Stream {
    fn keep(&mut self, typed: Typed) {
        self.kept_bytes += typed.bytes.len();
        self.kept.push_back((self.sent, typed));
        self.sent += 1;
        while self.kept_bytes > KEEP_BYTES {
            let Some((index, old)) = self.kept.pop_front() else {
                break;
            };
            self.floor = index + 1;
            self.kept_bytes -= old.bytes.len();
        }
    }

    fn confirm(&mut self, through: u64) {
        self.floor = self.floor.max(through);
        while self.kept.front().is_some_and(|(index, _)| *index < through) {
            let Some((_, old)) = self.kept.pop_front() else {
                break;
            };
            self.kept_bytes -= old.bytes.len();
        }
    }
}

/// The terminal a typed frame is for; `None` for any other frame.
const fn typed_terminal(frame: &FrameKind) -> Option<&ResourceId> {
    match frame {
        FrameKind::InputKey { terminal_id, .. } | FrameKind::InputPaste { terminal_id, .. } => {
            Some(terminal_id)
        }
        _ => None,
    }
}

impl ControlPlane {
    /// The token the next `HELLO` names: the dropped connection's.
    pub(super) fn typed_resume(&self) -> Option<[u8; 16]> {
        self.typed.dropped.as_ref().map(|(stream, _)| stream.token)
    }

    /// Queue a frame, assigning typed positions at drain after private
    /// destinations are revalidated.
    pub fn queue_frame(&mut self, frame: &FrameKind) {
        let bytes = encode(frame);
        let Some(terminal) = typed_terminal(frame) else {
            self.outbound.push(OutboundFrame::Ordinary(bytes));
            return;
        };
        // Only a transport drain can end a wait successfully. A new key
        // must not move the waiting prefix into the undated outbound queue.
        self.expire_typed();
        let typed = Typed {
            terminal: terminal.clone(),
            bytes,
        };
        // Follow the last waiting key. A retried prefix may have a later
        // deadline, but a new suffix must not outlive the tail it follows.
        if let Some(&(by, _)) = self
            .typed
            .resend
            .iter()
            .rfind(|(_, t)| t.terminal == typed.terminal)
        {
            self.typed.resend.push_back((by, typed));
        } else {
            self.outbound.push(OutboundFrame::Typed(typed));
        }
    }

    pub(super) fn sent_typed(&mut self, typed: Typed) -> Vec<u8> {
        if let Some(stream) = self.typed.live.as_mut() {
            let bytes = typed.bytes.clone();
            stream.keep(typed);
            return bytes;
        }
        self.typed.early += 1;
        typed.bytes
    }

    pub(super) const fn sent_private_paste(&mut self) {
        match &mut self.typed.live {
            Some(stream) => stream.sent += 1,
            None => self.typed.early += 1,
        }
    }

    /// A presentation can clear the head's fence without queuing a wire frame.
    pub(super) fn typed_resend_ready(&self) -> bool {
        self.typed
            .resend
            .front()
            .is_some_and(|(_, typed)| self.input_ready(&typed.terminal))
    }

    /// Send resent keys, in order, while the first one's terminal takes input.
    pub(super) fn flush_typed_resend(&mut self) {
        self.expire_typed();
        let before = self.typed.resend.len();
        while self.typed_resend_ready() {
            let Some((_, typed)) = self.typed.resend.pop_front() else {
                break;
            };
            self.outbound.push(OutboundFrame::Typed(typed));
        }
        if self.typed.resend.len() != before {
            self.typed.refresh_deadline();
        }
    }

    /// A probe goes out now, after every frame queued so far was written.
    pub(crate) const fn typed_probe_sent(&mut self) {
        if let Some(stream) = self.typed.live.as_mut() {
            stream.probe = Some(stream.sent);
        }
    }

    /// The probe came back: every typed frame written before it arrived.
    pub(crate) fn typed_probe_answered(&mut self) {
        if let Some(stream) = self.typed.live.as_mut()
            && let Some(through) = stream.probe.take()
        {
            stream.confirm(through);
        }
    }

    /// A new connection: a live one it replaces without a drop (a resync)
    /// still hands over its unconfirmed keys.
    pub(super) fn typed_connection_opened(&mut self) {
        self.typed_connection_lost();
        self.typed.early = 0;
    }

    pub(super) fn typed_connection_lost(&mut self) {
        let Some(mut stream) = self.typed.live.take() else {
            return;
        };
        // Keys queued after the last drain are certainly past the server count.
        for frame in &self.outbound {
            if let OutboundFrame::Typed(typed) = frame {
                stream.keep(typed.clone());
            }
        }
        if !stream.kept.is_empty() {
            self.typed.dropped = Some((stream, self.observed_time()));
        }
    }

    /// `HELLO_OK` arrived: settle the dropped connection's keys against the
    /// server's count and start counting this one's.
    pub(super) fn typed_negotiated(
        &mut self,
        server: &[u8],
        token: Option<[u8; 16]>,
        resumed: Option<u64>,
    ) {
        let now = self.observed_time();
        if !self.typed.resend.is_empty() && self.typed.resend_server != server {
            let lost = std::mem::take(&mut self.typed.resend).len();
            self.typed.resend_by = None;
            self.typed_lost(lost, MAY_NOT_HAVE_ARRIVED);
        }
        if let Some((mut old, dropped_at)) = self.typed.dropped.take() {
            let refused = match resumed {
                // The count is final: past it nothing arrived. Resend it
                // all, unless some was dropped for room or the drop is old.
                Some(count) if old.server == server => {
                    let whole = count >= old.floor;
                    old.confirm(count);
                    let recent = now.saturating_duration_since(dropped_at) <= RESEND_WITHIN;
                    (!whole || !recent).then_some(DID_NOT_ARRIVE)
                }
                // A restart, or a token the server let go: never replayed.
                _ => Some(MAY_NOT_HAVE_ARRIVED),
            };
            match refused {
                Some(message) => self.typed_lost(old.kept.len(), message),
                None if !old.kept.is_empty() => {
                    // A second drop can strand a prefix we already took
                    // off the queue. Restore it ahead of the waiting tail.
                    let by = now + WAIT_FOR_TERMINAL;
                    for (_, typed) in old.kept.into_iter().rev() {
                        self.typed.resend.push_front((by, typed));
                    }
                    self.typed.resend_server = server.to_vec();
                    self.typed.refresh_deadline();
                }
                None => {}
            }
        }
        self.typed.live = token.map(|token| Stream {
            token,
            server: server.to_vec(),
            sent: self.typed.early,
            floor: self.typed.early,
            kept: VecDeque::new(),
            kept_bytes: 0,
            probe: None,
        });
    }

    /// When resent keys stop waiting for their terminal.
    pub(crate) const fn typed_deadline(&self) -> Option<Instant> {
        self.typed.resend_by
    }

    /// Report resent keys whose terminal never took input again.
    pub(super) fn expire_typed(&mut self) -> bool {
        let now = self.observed_time();
        if self.typed_deadline().is_none_or(|by| now < by) {
            return false;
        }
        let before = self.typed.resend.len();
        self.typed.resend.retain(|(by, _)| now < *by);
        self.typed.refresh_deadline();
        let lost = before - self.typed.resend.len();
        self.typed_lost(lost, DID_NOT_ARRIVE);
        true
    }

    fn typed_lost(&mut self, frames: usize, message: &str) {
        if frames > 0 {
            self.push_event(Event::TypedInputLost(super::TypedLoss {
                frames,
                message: message.to_owned(),
            }));
        }
    }
}

impl TypedInput {
    fn refresh_deadline(&mut self) {
        self.resend_by = self.resend.iter().map(|(by, _)| *by).min();
    }
}

#[cfg(test)]
mod tests {
    use super::super::ControlOptions;
    use super::*;

    fn hello(token: u8, resumed: Option<u64>) -> FrameKind {
        let caps = phux_wire_fixtures::l3_caps()
            .with_typed_stream(Some([token; 16]))
            .with_typed_resumed(resumed);
        phux_wire_fixtures::HelloOk::new([0xAB; 16], caps).build()
    }

    fn key(text: &str) -> Vec<FrameKind> {
        super::super::keys::key_events_for_text(text)
            .into_iter()
            .map(|event| FrameKind::InputKey {
                terminal_id: ResourceId::local(1),
                event,
            })
            .collect()
    }

    #[test]
    fn resuming_another_terminal_does_not_extend_the_first_deadline()
    -> Result<(), super::super::ControlError> {
        let start = Instant::now();
        let mut plane = ControlPlane::new(start, ControlOptions::default());
        plane.connection_opened();
        plane.feed(hello(1, None))?;
        assert!(plane.send_text(&ResourceId::local(1), "a"));
        let _ = plane.take_outbound();
        plane.connection_lost(None);
        plane.connection_opened();
        plane.feed(hello(2, Some(0)))?;
        let deadline = start + WAIT_FOR_TERMINAL;
        assert_eq!(plane.typed_deadline(), Some(deadline));

        let resumed = start + Duration::from_millis(9_999);
        plane.observe_time(resumed);
        assert!(plane.send_text(&ResourceId::local(1), "c"));
        assert!(plane.send_text(&ResourceId::local(2), "b"));
        let _ = plane.take_outbound();
        plane.connection_lost(None);
        plane.connection_opened();
        plane.feed(hello(3, Some(0)))?;
        assert_eq!(plane.typed_deadline(), Some(deadline));
        assert!(!plane.expire_typed());
        plane.observe_time(deadline);
        assert!(plane.expire_typed());
        let second = resumed + WAIT_FOR_TERMINAL;
        assert_eq!(plane.typed_deadline(), Some(second));
        assert_eq!(plane.typed.resend.len(), 1);
        assert_eq!(plane.typed.resend[0].1.terminal, ResourceId::local(2));
        assert!(!plane.expire_typed());
        plane.observe_time(second);
        assert!(plane.expire_typed());
        assert_eq!(plane.typed_deadline(), None);
        let losses: Vec<_> = plane
            .take_events()
            .into_iter()
            .filter_map(|event| match event {
                Event::TypedInputLost(loss) => Some((loss.frames, loss.message)),
                _ => None,
            })
            .collect();
        assert_eq!(
            losses,
            [
                (2, DID_NOT_ARRIVE.to_owned()),
                (1, DID_NOT_ARRIVE.to_owned())
            ]
        );
        Ok(())
    }

    #[test]
    fn a_probe_answer_confirms_only_what_went_before_it() -> Result<(), super::super::ControlError>
    {
        let mut plane = ControlPlane::new(Instant::now(), ControlOptions::default());
        plane.connection_opened();
        plane.feed(hello(1, None))?;
        for frame in key("a") {
            plane.queue_frame(&frame);
        }
        assert!(!plane.take_outbound().is_empty());
        plane.typed_probe_sent();
        for frame in key("b") {
            plane.queue_frame(&frame);
        }
        plane.typed_probe_answered();
        plane.connection_lost(None);
        plane.connection_opened();

        // "a" is confirmed, so a count of 1 leaves only "b" to resend.
        plane.feed(hello(2, Some(1)))?;
        assert_eq!(plane.typed.resend.len(), 1);
        Ok(())
    }
}
