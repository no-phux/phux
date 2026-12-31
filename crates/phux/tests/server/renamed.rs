//! A flavor that another creator makes since: its blocks on record are of that
//! one from the next start on.

use std::path::Path;
use std::sync::Arc;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, FlavorRef, OnEnd};
use phux_creator_kit::toy::Echo;
use phux_server::server::{Config, Maker, SOCKET, serve};
use tokio_util::sync::CancellationToken;

use crate::client::{Client, rand_bytes};
use crate::life::{made, session};
use crate::server::{in_this_thread, plain, until};

/// What `does` says of a server in `dir` that runs for that long.
fn during<T>(
    dir: &Path,
    with: impl FnOnce(&mut Config) + Send,
    does: impl FnOnce(&Path) -> T,
) -> T {
    std::thread::scope(|scope| {
        let stop = CancellationToken::new();
        let mut config = plain(dir.to_owned(), stop.clone());
        with(&mut config);
        scope.spawn(move || in_this_thread(serve(config)).unwrap());
        let _stops = stop.drop_guard();
        let socket = dir.join(SOCKET);
        until("a socket", || {
            std::os::unix::net::UnixStream::connect(&socket).ok()
        });
        does(&socket)
    })
}

const OLD: &str = "toy.echo";
const NEW: &str = "toy.anew";

fn echo(by: &str) -> Opening {
    let made_by = FlavorRef {
        creator: by.parse().unwrap(),
        flavor: Echo::flavor(),
        from: None,
        base: None,
    };
    let mut opening = Opening::new(made_by, Echo::options("hello"));
    opening.block.on_end = OnEnd::Keep;
    opening
}

/// Wait until `block` is one of that creator.
fn is_of(client: &mut Client, block: BlockKey, creator: &str) {
    client.until(creator, |client| {
        let block = client.mirror.view().and_then(|view| view.block(block));
        block.is_some_and(|block| block.made_by.creator.as_str() == creator)
    });
}

#[test]
fn blocks_go_to_who_makes_their_flavor_now() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("two");
    let has_it = |config: &mut Config| config.creators = vec![Arc::new(Echo::default())];
    let (session, block) = during(&dir, has_it, |socket| {
        let mut client = Client::new(socket);
        let work = session(&mut client, "work");
        let open = Request::open_tab(work, None, &OpenTab::of(echo(OLD)));
        let block = made(&until("its creator", || {
            let applied = client.apply(OperationId::from_bytes(rand_bytes()), &open);
            applied.ok()
        }));
        is_of(&mut client, block, OLD);
        (work, block)
    });
    let moved = |config: &mut Config| {
        let mut maker = Maker::new(NEW.parse().unwrap(), vec!["phux".into(), "--help".into()]);
        maker.was = Some((OLD.parse().unwrap(), Echo::flavor()));
        config.programs = vec![maker];
    };
    during(&dir, moved, |socket| {
        let mut client = Client::new(socket);
        client.watch(session);
        is_of(&mut client, block, NEW);
        // It is asked, and not the one that had the name.
        let open = Request::open_tab(session, None, &OpenTab::of(echo(OLD)));
        let no = client.apply(OperationId::from_bytes(rand_bytes()), &open);
        let no = no.unwrap_err().message;
        assert!(no.contains(NEW), "{no}");
    });
}
