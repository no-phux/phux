//! Handing off a GUI app (`docs/authority.md#handing-off`): a person who
//! takes the input lease on an app's surface pauses everyone else's input
//! to that surface and to the tree beside it, their own input passes, and
//! handing it back lets the others through. Each change journals
//! `LeaseChanged`, the event the chained audit log mirrors.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    AgentEvent, Command, CommandResult, ControlClass, DocumentInput, ErrorCode, InputMode,
    RolePolicy, SpawnResource,
};
use phux_server_testkit::{assert_command_error, command, next_event};
use tokio::net::UnixStream;

use crate::common::{demo_parent, spawn_kind, subscribe};

fn click(id: &ResourceId) -> Command {
    Command::SendDocumentInput {
        terminal_id: id.clone(),
        intent: DocumentInput::Click { x: 1, y: 1 },
        control: None,
        on_behalf_of: None,
    }
}

/// Wait for `LeaseChanged` on `id`, held or not.
async fn lease_changed(events: &mut UnixStream, id: &ResourceId, held: bool) {
    next_event(events, |seen| {
        seen.terminal.as_ref() == Some(id)
            && matches!(&seen.event, AgentEvent::LeaseChanged { holder, .. } if holder.is_some() == held)
    })
    .await;
}

#[test]
fn a_person_driving_a_surface_pauses_other_input_to_the_app_until_handed_back() {
    phux_server_testkit::run_local(async {
        let (server, mut producer, parent) = demo_parent().await;
        let surface = SpawnResource::pixel_surface(parent.clone(), "window:test")
            .with_control(Some(ControlClass::Window));
        let surface = spawn_kind(&mut producer, 2, surface).await;
        let tree = SpawnResource::accessibility_tree(parent, "test")
            .with_control(Some(ControlClass::Window));
        let tree = spawn_kind(&mut producer, 3, tree).await;
        let mut events = server.connect().await;
        subscribe(&mut events, 1, None, Some(u64::MAX)).await;
        let mut person = server.connect().await;
        let mut agent = server.connect().await;

        let take = |mode| Command::AcquireInput {
            terminal_id: surface.clone(),
            mode,
            ttl_ms: 0,
        };
        // As the apps do: watch the surface as a viewer, then take it.
        let watch = Command::attach_terminal(surface.clone(), Some(RolePolicy::VIEWER));
        assert_eq!(command(&mut person, 9, watch).await, CommandResult::Ok);
        let taken = command(&mut person, 10, take(InputMode::Cooperative)).await;
        assert_eq!(taken, CommandResult::Ok);
        lease_changed(&mut events, &surface, true).await;

        // The surface and the tree beside it both wait on the person.
        for (request_id, id) in [(11, &surface), (12, &tree)] {
            let refused = command(&mut agent, request_id, click(id)).await;
            assert_command_error(&refused, ErrorCode::InputLeaseHeld);
        }
        let refused = command(&mut agent, 13, take(InputMode::Cooperative)).await;
        assert_command_error(&refused, ErrorCode::InputLeaseHeld);
        for (request_id, id) in [(14, &surface), (15, &tree)] {
            let passed = command(&mut person, request_id, click(id)).await;
            assert_eq!(passed, CommandResult::Ok, "the holder's own input passes");
        }

        let give = Command::ReleaseInput {
            terminal_id: surface.clone(),
        };
        assert_eq!(command(&mut person, 16, give).await, CommandResult::Ok);
        lease_changed(&mut events, &surface, false).await;
        for (request_id, id) in [(17, &surface), (18, &tree)] {
            let passed = command(&mut agent, request_id, click(id)).await;
            assert_eq!(passed, CommandResult::Ok, "handed back, input flows again");
        }

        drop((producer, events, person, agent));
        server.stop().await;
    });
}
