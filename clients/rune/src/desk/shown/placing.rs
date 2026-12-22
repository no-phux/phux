//! Where a new pane goes: into a tab of the session it was asked for in, and
//! nowhere while the window is between two sessions.

use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::wire::frame::{Command, CreatePlacement, FrameKind};

use super::*;
use crate::test_support::terminal::{Replica, organized};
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

fn key_of(client: &Client, session: u32) -> Option<SessionKey> {
    client.topology()?.session(session)?.key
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

/// "New Tab in Session" makes a tab there, whichever session shows.
#[test]
fn a_new_terminal_in_a_session_gets_a_tab_there() {
    let placing = ServerFeatureExtSet::with(&[ServerFeatureExt::CreatePlacement]);
    let capabilities = organized(ServerCapabilities::new().with_features_ext(placing));
    let replica = Replica::spread(80, 24, 2, 2, capabilities);
    let mut desk = window(&replica);
    for session in [2, 1] {
        let key = key_of(&replica.client, session);
        if let Some(key) = key {
            desk.new_terminal_in_session(key);
        }
        assert_eq!(created(&replica.client), [(key, true)]);
    }
    let key = key_of(&replica.client, 1);
    desk.new_terminal();
    assert_eq!(created(&replica.client), [(key, true)]);
}
