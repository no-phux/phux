//! Helpers shared by the metadata and event suites.

use std::path::{Path, PathBuf};

use phux_protocol::caps::{ClientCapabilities, ColorSupport, LayerSet, ServerFeatureExt};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{CommandResult, FrameKind};
use phux_server::LaunchCommand as CommandBuilder;
use tempfile::TempDir;
use tokio::net::UnixStream;

use phux_server_testkit::{SpawnedServer, command, send_frame};

/// Every layer, true color: what a full client advertises.
pub(crate) const fn full_caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_color_support(ColorSupport::TrueColor)
        .with_layers(LayerSet::all())
}

pub(crate) use phux_server_testkit::connect_as;

/// Whether `hello_ok` (a `HELLO_OK`) advertises `feature`.
pub(crate) fn advertises(hello_ok: &FrameKind, feature: ServerFeatureExt) -> bool {
    let FrameKind::HelloOk { server_caps, .. } = hello_ok else {
        panic!("expected HELLO_OK: {hello_ok:?}");
    };
    server_caps.features_ext.contains(feature)
}

/// Attach to `session` and return its focused pane.
pub(crate) async fn attach_pane(stream: &mut UnixStream, session: &str) -> ResourceId {
    phux_server_testkit::attach_focused(stream, session).await
}

/// `/bin/sh -c` that emits nothing until `release` exists, then runs `script`.
/// Tests write the file only after the server has installed their
/// subscription, so no startup latency can let the pane speak first.
pub(crate) fn gated_seed(release: &Path, script: &str) -> CommandBuilder {
    phux_server_testkit::sh(&format!(
        "until [ -f '{}' ]; do sleep 0.01; done; {script}",
        release.display(),
    ))
}

/// A server seeding session `demo` with [`gated_seed`] over `script`, and
/// the release file to write once the test's subscription is installed.
pub(crate) fn gated_server(script: &str) -> (SpawnedServer, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let release = tmp.path().join("release");
    let seed = gated_seed(&release, script);
    (SpawnedServer::seeded_in(tmp, "demo", seed), release)
}

/// `SUBSCRIBE_EVENTS { terminal: None }` plus a `GET_STATE` barrier: frames on
/// one connection are handled in order, so the reply proves the subscription
/// is installed (the subscribe itself is answered with no frame).
pub(crate) async fn subscribe_all(stream: &mut UnixStream, request_id: u32) {
    send_frame(stream, &phux_server_testkit::subscribe_events(None, None)).await;
    let get_state = phux_server_testkit::get_state();
    let barrier = command(stream, request_id, get_state).await;
    assert!(
        !matches!(barrier, CommandResult::Error { .. }),
        "{barrier:?}"
    );
}
