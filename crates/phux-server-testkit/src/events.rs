//! `EVENT` frames as the suites read them.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, EventStamp, FrameKind};
use tokio::net::UnixStream;

use crate::{WIRE_RECV_TIMEOUT, recv_until_deadline};

/// One observed `EVENT` frame.
#[derive(Debug, Clone)]
pub struct Seen {
    pub terminal: Option<ResourceId>,
    pub event: AgentEvent,
    pub stamp: Option<Box<EventStamp>>,
}

impl Seen {
    /// `frame` as an event, if it is one.
    #[must_use]
    pub fn from_frame(frame: FrameKind) -> Option<Self> {
        match frame {
            FrameKind::Event {
                terminal,
                event,
                stamp,
            } => Some(Self {
                terminal,
                event,
                stamp,
            }),
            _ => None,
        }
    }

    /// The journal sequence; panics on an unstamped event.
    #[must_use]
    pub fn seq(&self) -> u64 {
        self.stamp
            .as_ref()
            .expect("a journaled event is stamped")
            .seq
    }

    #[must_use]
    pub fn asked_id(&self) -> Option<&str> {
        match &self.event {
            AgentEvent::Asked { id, .. } => Some(id),
            _ => None,
        }
    }

    #[must_use]
    pub fn actor_name(&self) -> Option<&str> {
        self.stamp.as_ref()?.actor.as_ref()?.client_name.as_deref()
    }

    #[must_use]
    pub const fn is_gap(&self) -> bool {
        matches!(self.event, AgentEvent::JournalGap { .. })
    }
}

/// The next `EVENT` `pred` accepts, within [`WIRE_RECV_TIMEOUT`] overall.
pub async fn next_event(stream: &mut UnixStream, pred: impl Fn(&Seen) -> bool) -> Seen {
    let deadline = tokio::time::Instant::now() + WIRE_RECV_TIMEOUT;
    recv_until_deadline(stream, deadline, |_, frame| {
        Seen::from_frame(frame).filter(&pred)
    })
    .await
    .unwrap_or_else(|| panic!("no matching EVENT within {WIRE_RECV_TIMEOUT:?}"))
}
