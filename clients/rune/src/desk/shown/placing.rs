//! Where a new pane goes: into a tab of the session it was asked for in, and
//! nowhere while the window is between two sessions.

use phux_client_core::layout::SplitDir;
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::wire::frame::{Command, CreatePlacement, FrameKind};

use super::*;
use crate::test_support::terminal::Replica;
use crate::wire_fixture::outbound;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn window(replica: &Replica) -> Desk {
    let mut desk = replica.window();
    desk.show(&id(1), "budget");
    outbound(&replica.client);
    desk
}

/// The session, and whether it makes a tab, of each terminal asked for.
fn created(client: &Client) -> Vec<(Option<SessionKey>, bool)> {
    (outbound(client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::SpawnResource { .. } => Some((None, false)),
            FrameKind::Command {
                command:
                    Command::ResourceCreate {
                        session, placement, ..
                    },
                ..
            } => {
                let tab = matches!(placement.as_deref(), Some(CreatePlacement::NewGroup));
                Some((Some(session), tab))
            }
            _ => None,
        })
        .collect()
}

/// Session 2 was picked and its picture has not landed: session 1 is still
/// on screen.
fn between_sessions() -> (Replica, Desk) {
    let replica = Replica::home_only(80, 24, 2, 2);
    let mut desk = window(&replica);
    desk.show(&id(2), "s2");
    assert_eq!(replica.client.selected_session(), Some(2));
    assert_eq!(desk.displayed_session(), Some(1));
    outbound(&replica.client);
    (replica, desk)
}

/// A split or tab asked for then would be made in one session and written
/// into the other's layout, which refuses it.
#[test]
fn nothing_opens_between_two_sessions() {
    let (replica, mut desk) = between_sessions();
    desk.split(SplitDir::Horizontal);
    assert_eq!(created(&replica.client), []);
    desk.new_tab();
    assert_eq!(created(&replica.client), []);
    assert!(desk.connection.pending_splits.is_empty());
    assert!(crate::test_support::notice(&desk).contains("Still opening"));
}
