use bytes::Bytes;
use phux_protocol::caps::{BootstrapStreamProfile, ServerFeatureExtSet, ServerFeatureSet};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{CommandResult, ErrorCode, FrameKind, Scope, SpawnResult};
use phux_protocol::wire::info::SessionSnapshot;

#[cfg(doc)]
use super::ScriptedServer;
use super::{EndOfScript, OrgFixture, ScriptSpec};

/// What every 1.x server advertises (wire 1.0 first shipped in v0.111.0).
///
/// every word-0 bit but the transport-gated `QUIC_STREAMS`, and the extended
/// bits `PATH_QUERY` through `NATIVE_AGENT_LAUNCH`. Later bits stay opt-in.
#[must_use]
pub(crate) const fn baseline_features() -> (ServerFeatureSet, ServerFeatureExtSet) {
    use phux_protocol::caps::{ServerFeature, ServerFeatureExt};
    (
        ServerFeatureSet::all().without(ServerFeature::QuicStreams),
        ServerFeatureExtSet::with(&[
            ServerFeatureExt::PathQuery,
            ServerFeatureExt::ResizeCellPx,
            ServerFeatureExt::CommittedTeardown,
            ServerFeatureExt::AgentStreamResume,
            ServerFeatureExt::Organization,
            ServerFeatureExt::SessionKill,
            ServerFeatureExt::NativeAgent,
            ServerFeatureExt::PerfControl,
            ServerFeatureExt::SessionProject,
            ServerFeatureExt::FileDownload,
            ServerFeatureExt::Checkout,
            ServerFeatureExt::NativeAgentLaunch,
        ]),
    )
}

impl ScriptSpec {
    /// Inject one reply payload for every mutating organization request.
    /// Frame ordering and correlation stay those of the reference server.
    #[must_use]
    pub fn mutation_reply(mut self, reply: CommandResult) -> Self {
        self.mutation_reply = Some(reply);
        self
    }

    /// An empty script: handshake answered with the 1.x baseline features
    /// (see [`baseline_features`]), every command acked `Ok`.
    #[must_use]
    pub fn new() -> Self {
        let (server_features, server_features_ext) = baseline_features();
        Self {
            server_features,
            server_features_ext,
            server_features_ext2: phux_protocol::caps::ServerFeatureExt2Set::all(),
            ..Self::default()
        }
    }

    /// The additive features `HELLO_OK` advertises.
    #[must_use]
    pub const fn server_features(mut self, features: ServerFeatureSet) -> Self {
        self.server_features = features;
        self
    }

    /// The extended features (`HELLO_OK` word 1) the server advertises.
    #[must_use]
    pub const fn server_features_ext(mut self, features: ServerFeatureExtSet) -> Self {
        self.server_features_ext = features;
        self
    }

    /// The third-word features (`HELLO_OK` word 2) the server advertises.
    #[must_use]
    pub const fn server_features_ext2(
        mut self,
        features: phux_protocol::caps::ServerFeatureExt2Set,
    ) -> Self {
        self.server_features_ext2 = features;
        self
    }

    /// The `HELLO_OK.server_id` the scripted server names itself with: the
    /// incarnation a journal cursor belongs to (ADR-0123). Empty by default,
    /// which names no incarnation, so no cursor is issued.
    #[must_use]
    pub fn server_id(mut self, server_id: Vec<u8>) -> Self {
        self.server_id = server_id;
        self
    }

    /// The JSON a `GET_TERMINAL_STATE` is answered with (else a bare `Ok`:
    /// no process facet).
    #[must_use]
    pub fn terminal_state(mut self, json: &serde_json::Value) -> Self {
        self.terminal_state = Some(json.to_string());
        self
    }

    /// The snapshot a `GET_STATE` ack carries.
    #[must_use]
    pub fn state(mut self, snapshot: SessionSnapshot) -> Self {
        self.state = Some(snapshot);
        self
    }

    /// Snapshots returned in order by successive `GET_STATE` commands.
    #[must_use]
    pub fn states(mut self, snapshots: impl IntoIterator<Item = SessionSnapshot>) -> Self {
        self.states = snapshots.into_iter().collect();
        self
    }

    /// A hub's per-satellite degradation notice: an uncorrelated `ERROR`
    /// pushed ahead of the next command ack.
    #[must_use]
    pub fn degradation_notice(mut self, message: &str) -> Self {
        self.pre_ack.push(FrameKind::Error {
            request_id: None,
            code: ErrorCode::UnsupportedSatelliteRoute,
            message: message.to_owned(),
        });
        self
    }

    /// Answer `GET_METADATA` with `responder(scope, key)` for keys the
    /// session has not itself stored.
    #[must_use]
    pub fn metadata(
        mut self,
        responder: impl FnMut(&Scope, &str) -> Option<Vec<u8>> + Send + 'static,
    ) -> Self {
        self.metadata = Some(Box::new(responder));
        self
    }

    /// Refuse every metadata request with a correlated `ERROR`.
    #[must_use]
    pub fn refuse_metadata(mut self, code: ErrorCode, message: &str) -> Self {
        self.metadata_error = Some((code, message.to_owned()));
        self
    }

    /// Answer `HELLO` with `ERROR { code, message }` instead of `HELLO_OK`.
    ///
    /// A 0.9.x server refuses a newer client this way:
    /// [`ErrorCode::VersionIncompatible`] and
    /// `incompatible protocol: client offered <major>.<minor>.<patch>, server
    /// requires <major>.<minor>.x; ...` (`v0.110` `incompatible_protocol_message`).
    #[must_use]
    pub fn refuse_hello(mut self, code: ErrorCode, message: &str) -> Self {
        self.hello_error = Some((code, message.to_owned()));
        self
    }

    /// The screen a `GET_SCREEN` is answered with (else a bare `Ok`, which
    /// the client refuses).
    ///
    /// # Panics
    ///
    /// If `screen` does not serialize.
    #[must_use]
    pub fn screen(mut self, screen: &phux_core::screen::ScreenState) -> Self {
        self.screen = Some(serde_json::to_string(screen).expect("ScreenState serializes"));
        self
    }

    /// Append one frame to the stream pushed after `SUBSCRIBE_EVENTS`.
    #[must_use]
    pub fn push(mut self, frame: FrameKind) -> Self {
        self.script.push(frame);
        self
    }

    /// Append several frames to the post-subscription stream.
    #[must_use]
    pub fn extend(mut self, frames: impl IntoIterator<Item = FrameKind>) -> Self {
        self.script.extend(frames);
        self
    }

    /// Answer every organization command (`docs/organization.md`) from
    /// `fixture`, and `GET_STATE` too when no snapshot payload is set.
    #[must_use]
    pub fn organization(mut self, fixture: OrgFixture) -> Self {
        self.organization = Some(fixture);
        self
    }

    /// What the server does once the script is played.
    #[must_use]
    pub const fn end(mut self, end: EndOfScript) -> Self {
        self.end = end;
        self
    }

    /// Whether the pushed script contains a frame the reference server only
    /// fans out to a metadata subscriber, so [`ScriptedServer::run`] knows
    /// which `SUBSCRIBE_*` unlocks it.
    pub(super) fn script_needs_metadata_subscription(&self) -> bool {
        // A keyed script must hold the hang-up open past SUBSCRIBE_EVENTS.
        !self.keyed_script.is_empty()
            || self
                .script
                .iter()
                .any(|frame| matches!(frame, FrameKind::MetadataChanged { .. }))
    }
}
