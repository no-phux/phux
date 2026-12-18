//! Constructors for the frames and commands the suites send most.

use phux_protocol::ids::{ResourceId, SatelliteHost, ServerInstance};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::KeyEvent;
use phux_protocol::wire::frame::{
    Command, CommandResult, FrameKind, KillPrecondition, Scope, SpawnResource, SpawnResult,
};
use tokio::net::UnixStream;

use crate::{Spawn, command, recv_until, send_frame, spawn_resource};

/// Send `COMMAND { request_id, command }` without awaiting its reply.
pub async fn send_command(stream: &mut UnixStream, request_id: u32, command: Command) {
    send_frame(
        stream,
        &FrameKind::Command {
            request_id,
            command,
        },
    )
    .await;
}

/// `GET_SCREEN` of `terminal_id`: plain text, no scrollback.
#[must_use]
pub const fn get_screen(terminal_id: ResourceId) -> Command {
    Command::GetScreen {
        terminal_id,
        request_scrollback: None,
        cells: false,
        format: 0,
    }
}

/// Spawn a bound `/bin/cat`, through the hub to `satellite` or locally.
pub async fn spawn_bound(
    stream: &mut UnixStream,
    request_id: u32,
    satellite: Option<&str>,
) -> (ResourceId, ServerInstance) {
    let spawn = Spawn {
        satellite: satellite.map(SatelliteHost::new),
        resource: Some(Box::new(SpawnResource::default().with_bind_instance(true))),
        ..Spawn::command(&["/bin/cat"])
    };
    match spawn_resource(stream, request_id, spawn).await {
        SpawnResult::OkBound { id, instance } => (id, instance),
        other => panic!("a bind request must be answered bound: {other:?}"),
    }
}

/// Ask the spawning instance to kill a pane only while it remains unattached.
pub async fn kill_if(
    stream: &mut UnixStream,
    request_id: u32,
    pane: &ResourceId,
    instance: ServerInstance,
) -> CommandResult {
    let kill = Command::KillResourceIf {
        terminal_id: pane.clone(),
        precondition: KillPrecondition::spawned_and_unattached(instance),
        operation_id: None,
    };
    command(stream, request_id, kill).await
}

/// `KILL_RESOURCE` of `terminal_id` with no operation id.
#[must_use]
pub const fn kill(terminal_id: ResourceId) -> Command {
    Command::KillResource {
        terminal_id,
        operation_id: None,
    }
}

#[must_use]
pub const fn input_key(terminal_id: ResourceId, event: KeyEvent) -> FrameKind {
    FrameKind::InputKey { terminal_id, event }
}

#[must_use]
pub fn set_metadata(request_id: u32, scope: Scope, key: &str, value: Vec<u8>) -> FrameKind {
    FrameKind::SetMetadata {
        request_id,
        scope,
        key: key.to_owned(),
        value,
    }
}

#[must_use]
pub fn get_metadata(request_id: u32, scope: Scope, key: &str) -> FrameKind {
    FrameKind::GetMetadata {
        request_id,
        scope,
        key: key.to_owned(),
    }
}

/// Read one key, skipping unrelated frames until this request's reply arrives.
pub async fn read_metadata(
    stream: &mut UnixStream,
    request_id: u32,
    scope: Scope,
    key: &str,
) -> Option<Vec<u8>> {
    send_frame(stream, &get_metadata(request_id, scope, key)).await;
    recv_until(stream, |_, frame| match frame {
        FrameKind::MetadataValue {
            request_id: got,
            value,
        } if got == request_id => Some(value),
        _ => None,
    })
    .await
}

#[must_use]
pub fn subscribe_metadata(scope: Scope, key: &str) -> FrameKind {
    FrameKind::SubscribeMetadata {
        scope,
        key: key.to_owned(),
    }
}

#[must_use]
pub const fn subscribe_events(terminal: Option<ResourceId>, after_seq: Option<u64>) -> FrameKind {
    FrameKind::SubscribeEvents {
        terminal,
        after_seq,
    }
}

#[must_use]
pub const fn route_input(terminal_id: ResourceId, event: InputEvent) -> Command {
    Command::RouteInput { terminal_id, event }
}

/// An `APPLY_INPUT` of `events` with no quiet gate.
#[must_use]
pub const fn apply_input(
    operation_id: phux_protocol::ids::InputOperationId,
    terminal_id: ResourceId,
    events: Vec<InputEvent>,
) -> Command {
    Command::ApplyInput {
        operation_id,
        terminal_id,
        events,
        quiet_ms: None,
    }
}

/// `KILL_RESOURCES` of `ids` with no operation id.
#[must_use]
pub const fn kill_all(ids: Vec<ResourceId>) -> Command {
    Command::KillResources {
        ids,
        operation_id: None,
    }
}
