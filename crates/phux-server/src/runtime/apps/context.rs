//! What the host hands an app with each [`super::ResourceApp`] call.

use phux_protocol::caps::{BootstrapLimits, BootstrapProfile, ClientCapabilities};
use phux_protocol::ids::StreamId;

use crate::resource::ResourceHandle;
use crate::state::{ClientId, Outbound};

/// One client's stream onto one resource, ready to bootstrap.
#[derive(Debug)]
pub(crate) struct StreamBootstrap<'a> {
    /// Reserved by the host before the first bootstrap await.
    pub(crate) reservation: super::StreamReservation,
    pub(crate) client_id: ClientId,
    pub(crate) wire: &'a phux_protocol::ids::ResourceId,
    pub(crate) handle: &'a ResourceHandle,
    pub(crate) content_tx: &'a tokio::sync::mpsc::Sender<Outbound>,
    pub(crate) stream_id: StreamId,
    pub(crate) client_caps: ClientCapabilities,
    /// The negotiated Terminal bootstrap profile; `None` on a connection
    /// that offered none, which a Terminal refuses and other kinds ignore.
    pub(crate) profile: Option<BootstrapProfile>,
    pub(crate) limits: BootstrapLimits,
    /// A replay cursor, for kinds that resume from one.
    pub(crate) after_seq: Option<u64>,
}

/// The host-side check an app needs before it sees a local frame. These
/// distinctions preserve the wire's input, hint, and refusal semantics.
#[derive(Clone, Copy)]
pub(crate) enum FrameAdmission {
    /// No attachment is needed (e.g. exact resize or an in-band refusal).
    Unrestricted,
    /// Only a live subscriber may receive this frame's answer.
    Subscription,
    /// Attached input also respects retained exits, guardians, and leases.
    AttachedInput,
}
