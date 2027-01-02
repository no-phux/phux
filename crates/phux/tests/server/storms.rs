//! Much at once: clients that come and go, sizes, blocks, and output that no
//! honest program prints. Each time something asked for afterwards comes.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, CloseTarget, OnEnd};
use phux_protocol::v2::client as ask;

use crate::client::Client;
use crate::life::{command, made, session, sh};
use crate::server::{Server, until};

/// A block of the session `work` in which this runs.
fn runs(client: &mut Client, script: &str) -> BlockKey {
    let session = session(client, "work");
    let opening = command(&["/bin/sh", "-c", script]);
    made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))))
}

#[test]
fn clients_come_and_go_while_it_prints() {
    let server = Server::new();
    let mut first = Client::new(&server.socket());
    let script = "i=0; while :; do i=$((i+1)); echo \"tick-$i\"; sleep 0.01; done";
    let block = runs(&mut first, script);
    let view = first.open_view(block, Some((80, 24)));
    for round in 0..4 {
        let mut all: Vec<_> = (0..9).map(|_| Client::new(&server.socket())).collect();
        for client in &mut all {
            let view = client.open_view(block, Some((80, 24)));
            client.shows(view, "tick-");
        }
        // They leave in another order than they came.
        all.rotate_left(round);
        drop(all);
    }
    let had = first.views[&view].last;
    first.until("more of it", |first| first.views[&view].last > had);
    until("the others are gone", || {
        (first.host_view().clients.len() == 1).then_some(())
    });
}

/// Whoever comes while the program ends hears of it.
#[test]
fn clients_that_come_while_it_ends_hear_so() {
    let server = Server::new();
    let mut first = Client::new(&server.socket());
    let work = session(&mut first, "work");
    for _ in 0..8 {
        let mut opening = command(&["/bin/sh", "-c", "read -r line"]);
        opening.block.on_end = OnEnd::Keep;
        let open = Request::open_tab(work, None, &OpenTab::of(opening));
        let block = made(&first.done(&open));
        let view = first.open_view(block, Some((80, 24)));
        let mut late = Client::new(&server.socket());
        first.type_in(view, "\n");
        let view = late.open_view(block, Some((80, 24)));
        late.until("its end", |late| late.views[&view].end.is_some());
    }
}

#[test]
fn the_last_of_many_sizes_is_the_one() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let block = runs(&mut client, "while :; do stty size; sleep 0.02; done");
    let view = client.open_view(block, Some((200, 60)));
    client.shows(view, "60 200");
    // One that has no cell is refused, and the others count.
    for size in [(100, 30), (0, 0), (1, 1), (1, 200), (200, 1), (1000, 1000)] {
        client.resize(view, size.0, size.1);
    }
    let (mut width, mut height) = (200_u32, 60_u32);
    while width > 1 || height > 1 {
        width = width.saturating_sub(7).max(1);
        height = height.saturating_sub(3).max(1);
        client.resize(view, width, height);
    }
    for _ in 0..20 {
        for (width, height) in [(1, 1), (4, 2), (1, 3), (2, 1)] {
            client.resize(view, width, height);
        }
    }
    client.resize(view, 128, 42);
    client.shows(view, "42 128");
    assert_eq!(client.refused.len(), 1, "{:?}", client.refused);
}

#[test]
fn many_blocks_are_opened_and_closed_at_once() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let blocks: Vec<_> = std::thread::scope(|all| {
        let opens = |()| {
            all.spawn(|| {
                let mut client = Client::new(&server.socket());
                let open = Request::open_tab(session, None, &OpenTab::of(sh()));
                made(&client.done(&open))
            })
        };
        let all = [(); 24].map(opens);
        all.map(|one| one.join().unwrap()).into()
    });
    assert_eq!(client.session_view().blocks.len(), 24);
    std::thread::scope(|all| {
        // Each twice, of which one may come too late.
        for block in blocks.iter().chain(&blocks) {
            all.spawn(|| {
                let mut client = Client::new(&server.socket());
                let close = Request::close(CloseTarget::Block(*block), 0);
                let operation = phux_core::OperationId::from_bytes(crate::client::rand_bytes());
                drop(client.apply(operation, &close));
            });
        }
    });
    client.until("all are gone", |client| {
        let view = client.mirror.view();
        view.is_some_and(|view| view.blocks().next().is_none())
    });
}

/// Two megabytes without the end of a line, bytes that mean nothing, pages
/// that are turned quickly, and letters of many parts.
#[test]
fn nothing_that_is_printed_stops_it() {
    let floods = [
        "yes X | head -c 2000000 | tr -d '\\n'",
        "for i in $(seq 200); do printf '\\001\\002\\007\\010\\013\\014\\016\\017\\033\\033[\\033]'; \
         done; printf '\\033\\\\\\033[0m'",
        "for i in $(seq 100); do printf '\\033[?1049hthere%d\\033[?1049lhere%d\\r\\n' $i $i; done",
        "for i in $(seq 150); do printf '\\344\\275\\240\\345\\245\\275e\\314\\201e\\314\\200'; \
         printf '\\360\\237\\221\\250\\342\\200\\215\\360\\237\\221\\251\\342\\200\\215\\360\\237\\221\\247'; done",
    ];
    let server = Server::new();
    for (n, flood) in floods.iter().enumerate() {
        let mut client = Client::new(&server.socket());
        let opening = command(&[
            "/bin/sh",
            "-c",
            &format!("read -r go; {flood}; echo; echo all of it; cat"),
        ]);
        let work = session(&mut client, &format!("work-{n}"));
        let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
        let view = client.open_view(block, Some((80, 24)));
        client.type_in(view, "\n");
        client.shows(view, "all of it");
        // Who comes now gets a picture of it.
        let mut late = Client::new(&server.socket());
        let view = late.open_view(block, Some((80, 24)));
        late.shows(view, "all of it");
    }
}

/// What is under way comes before a letter, which over a slow line takes long:
/// this much is most of a second at 1 Mbit. The system holds 64 KiB of it. One
/// message can be 32 KiB, so a single letter says little.
#[test]
fn a_letter_waits_for_little_of_what_another_block_prints() {
    const MOST: usize = 104 * 1024;
    let server = Server::new();
    let mut near = Client::new(&server.socket());
    let work = session(&mut near, "work");
    let [typed, flood] = ["exec cat", "while :; do seq 100000 199999; done"].map(|script| {
        let tab = OpenTab::of(command(&["/bin/sh", "-c", script]));
        made(&near.done(&Request::open_tab(work, None, &tab)))
    });
    let seen = near.open_view(typed, Some((80, 24)));
    near.open_view(flood, Some((80, 24)));
    let mut slow = Client::new(&server.socket());
    let view = slow.open_view(typed, Some((80, 24)));
    let beside = slow.open_view(flood, Some((80, 24)));
    let mut waited = [0; 9];
    for (n, waited) in waited.iter_mut().enumerate() {
        let letter = format!("letter-{n};");
        let had = slow.views[&beside].cuts;
        slow.until("a new picture, as it was behind", |slow| {
            slow.views[&beside].cuts > had
        });
        // It reads nothing until there is more than it can be sent.
        let enough = near.read + 2_000_000;
        near.until("much of it", |near| near.read > enough);
        // As a client at another computer does, to hear whether it is there.
        slow.send(ask::Ping { nonce: 1 });
        slow.type_in(view, &letter);
        near.shows(seen, &letter);
        let before = slow.read;
        slow.shows(view, &letter);
        *waited = slow.read - before;
    }
    waited.sort_unstable();
    assert!(waited[4] <= MOST, "letters came behind {waited:?} bytes");
}
