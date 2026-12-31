//! A tile here of a block that runs on a linked computer.

use phux_core::block::{BlockKey, Home, HostKey};
use phux_protocol::v2 as wire;

use crate::box_there::Any;
use crate::client::{Client, same};
use crate::server::until;

/// Watch the session "here", and say what its other block is.
fn guest(near: &Any) -> (Client, BlockKey, HostKey) {
    let mut client = Client::new(&near.socket());
    let view = client.host_view();
    let here = view
        .sessions
        .iter()
        .find(|line| line.session.name == "here");
    client.watch(same(&here.unwrap().session.key));
    let found = client.mirror.view().unwrap().blocks().find_map(|block| {
        let Home::On(host) = &block.home else {
            return None;
        };
        assert!(block.borrowed);
        Some((block.key, *host))
    });
    let (block, host) = found.expect("a tile of the other computer");
    (client, block, host)
}

fn name_of(view: &wire::HostView, host: HostKey) -> Option<&str> {
    let mut hosts = view.hosts.iter();
    let line = hosts.find(|line| line.host.as_bytes() == host.as_bytes())?;
    Some(&line.name)
}

#[test]
fn what_runs_on_a_linked_computer_has_a_tile_here_and_goes_on_without_it() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    let said = near.does(&["insert-pane", "@1", "box/@1"]);
    assert_eq!(said, "box/@1 is shown as @2 beside @1\n");
    let (mut client, block, host) = guest(&near);
    let view = client.host_view();
    assert_ne!(view.host.as_bytes(), host.as_bytes());
    assert_eq!(name_of(&view, host), Some("box"));

    // Nothing of it is here to look at or to type into.
    let snapshot = near.says(&["snapshot", "@2"]);
    assert_ne!(snapshot.code, Some(0), "{snapshot:?}");

    // It keeps its place and its computer when the server starts again.
    let mut near = near;
    if let Any::Two(server) = &mut near {
        server.restart();
    }
    let (mut client, again, there) = guest(&near);
    assert_eq!((again, there), (block, host));
    assert_eq!(name_of(&client.host_view(), host), Some("box"));

    near.does(&["kill", "@2", "--yes"]);
    until("it leaves", || {
        let view = near.does(&["ls", "here", "--json"]);
        (!view.contains("\"@2\"")).then_some(())
    });
    far.does(&["snapshot", "@1"]);
}

#[test]
fn a_tile_is_not_made_of_what_is_not_there() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    for (other, why) in [
        ("box/@7", "`box/@7`"),
        ("elsewhere/@1", "no computer 'elsewhere'"),
    ] {
        let said = near.says(&["insert-pane", "@1", other]);
        assert_ne!(said.code, Some(0));
        assert!(said.err.contains(why), "{said:?}");
    }
}
