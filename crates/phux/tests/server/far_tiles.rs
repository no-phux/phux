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

#[test]
fn a_pane_is_started_on_a_linked_computer_and_shown_here_in_one_step() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    let spawn = ["spawn", "--satellite", "box", "--json"];
    let key = "0123456789abcdef0123456789abcdef";
    let beside = ["--target", "@1", "--split", "vertical"];
    let once = ["--idempotency-key", key, "--", "/bin/cat"];
    let made = near.does(&[&spawn[..], &beside, &once].concat());
    let said: serde_json::Value = serde_json::from_str(&made).unwrap();
    assert_eq!(said["satellite"], "box");
    assert_eq!(said["terminal_id"], 2);
    assert_eq!(said["session"], "work");
    assert_eq!(said["shown_as"], 2);
    assert_eq!(said["block"]["at"], "box/@2");
    let (mut client, block, host) = guest(&near);
    assert_eq!(said["block"]["id"], block.to_string());
    assert_eq!(name_of(&client.host_view(), host), Some("box"));

    // Asked again, it makes and shows no second one.
    let again = near.does(&[&spawn[..], &beside, &once].concat());
    let again: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_eq!(again["replayed"], true);
    assert_eq!(again["block"]["id"], said["block"]["id"]);
    assert_eq!(again["shown_as"], 2);
    let count = |on: &Any, session| on.does(&["ls", session, "--json"]).matches("\"@").count();
    assert_eq!(count(&far, "work"), count(&near, "here"));

    // A folder that is not there does not stop it.
    let gone = near.home().join("not-there");
    let folder = ["--cwd", gone.to_str().unwrap()];
    near.does(&[&spawn[..], &beside, &folder].concat());
}

#[test]
fn nothing_is_started_there_that_cannot_be_shown_here() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    for (args, why) in [
        (&["--satellite", "box", "--target", "@7"][..], "@7"),
        (&["--satellite", "box"], "needs `--target`"),
        (&["--satellite", "elsewhere", "--target", "@1"], "elsewhere"),
    ] {
        let said = near.says(&[&["spawn"][..], args].concat());
        assert_ne!(said.code, Some(0));
        assert!(said.err.contains(why), "{said:?}");
    }
    let there = far.does(&["ls", "work", "--json"]);
    assert!(!there.contains("\"@2\""), "{there}");

    // One that did not start is kept there, and named so: `@2` here may be another.
    let start = ["spawn", "--satellite", "box", "--target", "@1"];
    let said = near.says(&[&start[..], &["--", "/not/there"]].concat());
    assert!(said.err.contains("program of box/@2 did"), "{said:?}");
    assert!(said.err.contains("rm --yes box/@2`"), "{said:?}");
}
