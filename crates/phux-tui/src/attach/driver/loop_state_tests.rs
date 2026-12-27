use super::*;
use crate::attach::pane_state::PaneSlot;
use crate::layout::ArrangementDoc;
use phux_client::agent_meta::AgentRecord;
use phux_protocol::WindowId;
use phux_protocol::caps::{BootstrapLimits, BootstrapProfile, ServerFeature, ServerFeatureSet};
use phux_protocol::ids::SessionId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::input::key::{ModSet, PhysicalKey};
use phux_protocol::wire::frame::Scope;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

#[path = "loop_state_tests/agent_streams.rs"]
mod agent_streams;

#[path = "loop_state_tests/attach_sizing.rs"]
mod attach_sizing;
#[path = "loop_state_tests/extensions.rs"]
mod extensions;
#[path = "loop_state_tests/geometry_identity.rs"]
mod geometry_identity;

/// Keep the fixture's large native owner out of every caller's async stack.
type OwnedLoop = Box<SessionLoop>;

/// A fresh raw synthesized-VT attach loop over one end of a socket pair.
///
/// The server end stays a raw socket: each test wraps it in a
/// [`Connection`], reads it as bytes, or holds it unread.
struct LoopRig {
    state: OwnedLoop,
    client: Connection,
    server: tokio::net::UnixStream,
    out: Vec<u8>,
}

impl LoopRig {
    fn new(features: ServerFeatureSet, features_ext: phux_protocol::ServerFeatureExtSet) -> Self {
        let (client, server) = tokio::net::UnixStream::pair().unwrap();
        let negotiated = NegotiatedBootstrap {
            profile: BootstrapProfile::SynthesizedVtRaw,
            limits: BootstrapLimits::default(),
            server_features: features,
            server_features_ext: features_ext,
            server_features_ext2: phux_protocol::caps::ServerFeatureExt2Set::new(),
        };
        let state = Box::new(
            SessionLoop::new(
                negotiated,
                shipped_settings(),
                None,
                EntryPick::default(),
                None,
            )
            .unwrap(),
        );
        Self {
            state,
            client: Connection::from_stream(client),
            server,
            out: Vec::new(),
        }
    }

    /// A loop on a server advertising nothing.
    fn plain() -> Self {
        Self::new(
            ServerFeatureSet::new(),
            phux_protocol::ServerFeatureExtSet::new(),
        )
    }

    async fn bootstrapped(mut self, attached: FrameKind) -> Self {
        self.state
            .bootstrap(&mut self.client, &mut self.out, attached, None)
            .await
            .unwrap();
        self
    }
}

/// The shipped default settings, as a config with no overrides reads them.
/// Never the config of whoever runs the tests: their keys are not these.
fn shipped_settings() -> crate::settings::TuiSettings {
    let config = phux_config::parse_with_defaults("", std::path::Path::new("t.toml"))
        .expect("shipped defaults parse");
    crate::settings::TuiSettings::tolerant_from(&config)
}

/// Publish `seeds` as the mirror's kernel and pane slots.
fn publish_panes(state: &mut SessionLoop, seeds: &[(&ResourceId, u16, u16, &[u8])]) {
    let (kernel, _effects, panes) = crate::attach::pane_state::published_test_state(seeds);
    state.mirror.engine_kernel = kernel;
    state.mirror.panes = panes;
}

/// Publish one pane of `bytes` and show it alone and focused, with the
/// layout read settled.
fn show_alone(state: &mut SessionLoop, pane: &ResourceId, size: (u16, u16), bytes: &[u8]) {
    publish_panes(state, &[(pane, size.0, size.1, bytes)]);
    state.mirror.workspace = ArrangementDoc::single(pane.clone());
    state.mirror.focused_resource = Some(pane.clone());
    state.layout_read_complete = true;
}

/// Read the arrangement off an in-memory record holding `stored` and adopt
/// it: the attach's first read until one has settled, a change after.
async fn settle_layout(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    stored: Option<ArrangementDoc>,
) {
    let session = state.peers.focused_session.expect("a focused session");
    state.arrangement = Some(crate::attach::arrangement_link::ArrangementLink::memory(
        session, stored,
    ));
    state.arrangement_read_owed = true;
    let mut repaint = RepaintAccumulator::default();
    state
        .settle_arrangement_read(client, out, None, &mut repaint)
        .await
        .unwrap();
    state.drain_repaint(out, None, &mut repaint);
}

/// Settle an owed arrangement read with no repaint to drain.
async fn settle_read(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>) {
    state
        .settle_arrangement_read(client, out, None, &mut RepaintAccumulator::default())
        .await
        .unwrap();
}

/// Dispatch `events` against the loop's own sidebar.
async fn dispatch(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    events: Vec<InputEvent>,
) {
    let sidebar = state.sidebar();
    state
        .dispatch_batch(client, out, sidebar, events)
        .await
        .expect("dispatch");
}

/// The in-memory record [`settle_layout`] installed.
fn stored_layout(state: &SessionLoop) -> &crate::attach::arrangement_link::Memory {
    state.arrangement.as_ref().expect("a link").stored()
}

/// A key press for `spec`, as the attach parser decodes it.
fn chord_press(spec: &str) -> InputEvent {
    let chord = phux_config::keybind::parse_chord(spec).expect("chord");
    InputEvent::Key(crate::test_util::press_mods(chord.key, chord.modifiers))
}

// Keep the test namespace and snapshot identity while grouping by responsibility.
include!("loop_state_tests/layout_read.rs");
include!("loop_state_tests/bootstrap_resize.rs");
include!("loop_state_tests/sidebar_metadata.rs");
include!("loop_state_tests/satellite_attach.rs");
include!("loop_state_tests/satellite_strays.rs");
include!("loop_state_tests/session_metadata.rs");
include!("loop_state_tests/peer_arrangements.rs");
include!("loop_state_tests/review.rs");
include!("loop_state_tests/frame_outcomes.rs");
include!("loop_state_tests/layout_healing.rs");
include!("loop_state_tests/repaint.rs");
include!("loop_state_tests/input_effects.rs");
include!("loop_state_tests/typed_while_closing.rs");
include!("loop_state_tests/view_switch.rs");
include!("loop_state_tests/arrangement_recovery.rs");
include!("loop_state_tests/newer_server.rs");
include!("loop_state_tests/popup_exits.rs");
include!("loop_state_tests/surface_leaves.rs");
include!("loop_state_tests/kitty_heal.rs");
include!("loop_state_tests/mouse_hover.rs");
include!("loop_state_tests/escape_wait.rs");
include!("loop_state_tests/agent_forward.rs");
