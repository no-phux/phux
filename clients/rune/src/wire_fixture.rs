//! Frames the tests feed an embedded client, as a server would send them.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_client_runtime::control::{ControlOptions, ControlPlane};
use phux_protocol::caps::{
    BootstrapStreamProfile, ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandValue, ErrorCode, FrameKind, OrganizationPage};
use phux_protocol::wire::info::SessionSnapshot;
use phux_wire_fixtures::{BootstrapOptions, HelloOk, bootstrap_frames_with, decode_one};

/// What the client has sent since last asked.
pub(crate) fn outbound(client: &Client) -> Vec<FrameKind> {
    client
        .take_outbound()
        .iter()
        .map(|bytes| decode_one(bytes))
        .collect()
}

/// Server `server`'s hello, with the organization features when `organized`.
pub(crate) fn hello(server: u8, organized: bool) -> FrameKind {
    let hello = HelloOk::new(vec![server; 16], ServerCapabilities::new());
    if !organized {
        return hello.build();
    }
    hello
        .features_ext(ServerFeatureExtSet::with(&[
            ServerFeatureExt::Organization,
            ServerFeatureExt::SlotTabs,
        ]))
        .build()
}

/// Server `server`'s hello advertising exactly `features`.
pub(crate) fn hello_with(server: u8, features: &[ServerFeatureExt]) -> FrameKind {
    HelloOk::new(vec![server; 16], ServerCapabilities::new())
        .features_ext(ServerFeatureExtSet::with(features))
        .build()
}

/// An embedded client of `options` that opened its connection and heard
/// server 1's hello with `caps`, and what it sent in answer.
pub(crate) fn greeted(
    options: ControlOptions,
    caps: ServerCapabilities,
) -> (Arc<Client>, Vec<FrameKind>) {
    let client = Arc::new(phux_client_runtime::Runtime::embedded(options));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(HelloOk::new(vec![1; 16], caps).build())
        .unwrap();
    let sent = outbound(&client);
    (client, sent)
}

/// Capabilities advertising exactly the extended `features`.
pub(crate) fn caps(features: &[ServerFeatureExt]) -> ServerCapabilities {
    ServerCapabilities::new().with_features_ext(ServerFeatureExtSet::with(features))
}

/// Answer the organization seed in `sent` with `page`.
pub(crate) fn organization(client: &Client, sent: &[FrameKind], page: OrganizationPage) {
    let request_id = organization_request(sent).expect("an organization seed");
    answer(
        client,
        request_id,
        CommandValue::OrganizationPage(Box::new(page)),
    );
}

/// The attach in `sent`.
pub(crate) fn attach_id(sent: &[FrameKind]) -> Option<u32> {
    sent.iter().find_map(|frame| match frame {
        FrameKind::Attach { attach_id, .. } => Some(*attach_id),
        _ => None,
    })
}

/// The request id of the first command in `sent` that `is` picks.
pub(crate) fn request(sent: &[FrameKind], is: impl Fn(&Command) -> bool) -> Option<u32> {
    sent.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command,
        } if is(command) => Some(*request_id),
        _ => None,
    })
}

/// The organization seed request in `sent`.
pub(crate) fn organization_request(sent: &[FrameKind]) -> Option<u32> {
    request(sent, |c| matches!(c, Command::GetOrganization { .. }))
}

/// Answer `request_id` with `value`.
pub(crate) fn answer(client: &Client, request_id: u32, value: CommandValue) {
    client
        .feed(phux_wire_fixtures::command_value(request_id, value))
        .unwrap();
}

/// A whole bootstrap of `terminal`: begin, one chunk of `payload`, ready.
pub(crate) fn bootstrap_frames(
    terminal: &ResourceId,
    ids: [u64; 2],
    profile: BootstrapStreamProfile,
    size: [u16; 2],
    payload: &[u8],
) -> [FrameKind; 3] {
    let options = BootstrapOptions {
        profile,
        ..BootstrapOptions::default()
    };
    bootstrap_frames_with(terminal, ids, size, payload, options)
}

/// [`bootstrap_frames`] of a terminal's `payload`, fed.
pub(crate) fn bootstrap(
    client: &Client,
    terminal: &ResourceId,
    ids: [u64; 2],
    size: [u16; 2],
    payload: &[u8],
) {
    let profile = BootstrapStreamProfile::SynthesizedVtRaw;
    for frame in bootstrap_frames(terminal, ids, profile, size, payload) {
        client.feed(frame).unwrap();
    }
}

/// The server's answer to attach `attach_id`: `snapshot`, as client 1.
pub(crate) fn attached(client: &Client, attach_id: u32, snapshot: SessionSnapshot) {
    client
        .feed(phux_wire_fixtures::attached(attach_id, snapshot, 1))
        .unwrap();
}

/// Refuse `request_id` with `code` and `message`.
pub(crate) fn refuse(client: &Client, request_id: u32, code: ErrorCode, message: &str) {
    client
        .feed(phux_wire_fixtures::command_err(request_id, code, message))
        .unwrap();
}
