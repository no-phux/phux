//! Who alone may type into a block.

use phux_client_core::blocks::{Holder, OpenTab, Request};
use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::{Hello, Hold};
use phux_protocol::v2::server::EndWhy;
use phux_protocol::wire::frame::ErrorCode;

use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::Server;

/// Two clients that both show a program which repeats what it gets.
struct Both {
    server: Server,
    one: Client,
    two: Client,
    block: BlockKey,
    first: StreamId,
    second: StreamId,
}

fn both() -> Both {
    let server = Server::new();
    let mut one = Client::new(&server.socket());
    let session = session(&mut one, "work");
    let mut two = Client::new(&server.socket());
    two.watch(session);
    let script = "stty raw -echo; printf ready; exec cat";
    let cat = command(&["/bin/sh", "-c", script]);
    let block = made(&one.done(&Request::open_tab(session, None, &OpenTab::of(cat))));
    let first = one.open_view(block, Some((80, 24)));
    let second = two.open_view(block, Some((80, 24)));
    one.shows(first, "ready");
    two.shows(second, "ready");
    Both {
        server,
        one,
        two,
        block,
        first,
        second,
    }
}

/// Who may type, as this client was told: nobody alone, itself or another.
fn typed_by(client: &Client, block: BlockKey) -> Option<bool> {
    let live = client.mirror.view().unwrap().live_of(block).unwrap();
    match live.typed_by(Some(client.id)) {
        Holder::Nobody => None,
        Holder::Us => Some(true),
        Holder::Other(_) => Some(false),
    }
}

/// Type something that is not let in.
fn is_refused(client: &mut Client, view: StreamId, text: &str, holder: u32) {
    let had = client.refused.len();
    client.type_in(view, text);
    client.until("a refusal", |client| client.refused.len() > had);
    let refused = client.refused.last().unwrap();
    assert_eq!(refused.stream, view);
    assert_eq!(refused.refusal.reason, "held");
    let held_by = refused.refusal.held_by.as_ref().unwrap();
    assert_eq!(held_by.id, holder);
}

#[test]
fn only_the_holder_types_until_it_gives_that_up() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, None).unwrap();
    on.one
        .until("ours", |one| typed_by(one, block) == Some(true));
    on.two
        .until("theirs", |two| typed_by(two, block) == Some(false));
    is_refused(&mut on.two, on.second, "<no>", on.one.id);
    on.one.type_in(on.first, "<yes>");
    on.two.shows(on.second, "<yes>");
    // Whoever reads the session now is told the same.
    let mut late = Client::new(&on.server.socket());
    late.watch(on.one.session.unwrap());
    assert_eq!(typed_by(&late, block), Some(false));
    // What another one holds is not this one's to give up.
    let no = on.two.lease(block, Hold::Release, None).unwrap_err();
    assert_eq!(no.code, ErrorCode::InputLeaseHeld);
    let refusal = no.refusal.unwrap();
    assert_eq!(refusal.reason, "held");
    assert_eq!(refusal.held_by.as_ref().unwrap().id, on.one.id);
    on.one.lease(block, Hold::Release, None).unwrap();
    // Nobody has it, and giving it up again is fine.
    on.one.lease(block, Hold::Release, None).unwrap();
    on.two
        .until("anyone's", |two| typed_by(two, block).is_none());
    on.two.type_in(on.second, "<and us>");
    on.one.shows(on.first, "<yes><and us>");
    assert!(!on.one.views[&on.first].text().contains("<no>"));
}

#[test]
fn a_person_takes_it_back() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, None).unwrap();
    on.two.lease(block, Hold::Take, None).unwrap();
    on.one
        .until("theirs", |one| typed_by(one, block) == Some(false));
    is_refused(&mut on.one, on.first, "<no>", on.two.id);
    on.two.type_in(on.second, "<yes>");
    on.one.shows(on.first, "<yes>");
    assert!(!on.one.views[&on.first].text().contains("<no>"));
}

#[test]
fn without_a_time_it_ends_with_the_connection() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, None).unwrap();
    on.two
        .until("theirs", |two| typed_by(two, block) == Some(false));
    drop(on.one);
    on.two
        .until("anyone's", |two| typed_by(two, block).is_none());
    on.two.type_in(on.second, "<free>");
    on.two.shows(on.second, "<free>");
}

/// As that of a command that takes it and is gone.
#[test]
fn with_a_time_it_outlives_the_connection() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, Some(1_500)).unwrap();
    drop(on.one);
    let mut late = Client::new(&on.server.socket());
    late.watch(on.two.session.unwrap());
    assert_eq!(typed_by(&late, block), Some(false));
    // Whoever took it is the person here too.
    on.two.type_in(on.second, "<mine>");
    on.two.shows(on.second, "<mine>");
    on.two
        .until("anyone's", |two| typed_by(two, block).is_none());
}

#[test]
fn it_ends_in_time_unless_it_is_taken_again() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, Some(200)).unwrap();
    on.two
        .until("theirs", |two| typed_by(two, block) == Some(false));
    on.two
        .until("anyone's", |two| typed_by(two, block).is_none());
    on.one.lease(block, Hold::Take, Some(200)).unwrap();
    // Without an end, and the end of the earlier one does not end this.
    on.one.lease(block, Hold::Take, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    is_refused(&mut on.two, on.second, "<no>", on.one.id);
}

/// The holder is there and asks, but reads no answer. Once too much waits for
/// it, the server lets it go, and what it held.
#[test]
fn it_ends_when_the_holder_reads_no_more() {
    let mut on = both();
    let block = on.block;
    on.one.lease(block, Hold::Take, None).unwrap();
    on.two
        .until("theirs", |two| typed_by(two, block) == Some(false));
    on.one.asks_until_let_go();
    on.two
        .until("anyone's", |two| typed_by(two, block).is_none());
    on.two.type_in(on.second, "<free>");
    on.two.shows(on.second, "<free>");
}

#[test]
fn a_lease_is_not_pinned() {
    let mut on = both();
    for claim in [Hold::Pin, Hold::Unpin] {
        let no = on.one.lease(on.block, claim, None).unwrap_err();
        assert_eq!(no.refusal.unwrap().reason, "no_such_claim");
    }
    assert_eq!(typed_by(&on.one, on.block), None);
}

/// A block goes where somebody may do nothing: their view of it ends, and nobody waits for them to let it go.
#[test]
fn it_ends_when_the_block_goes_where_the_holder_may_not() {
    let mut on = both();
    let block = on.block;
    let work = on.one.session.unwrap();
    let mut hello = Hello::new("a guest");
    hello.within = Some(vec![format!("*@session:{work}")]);
    let mut guest = Client::greets(&on.server.socket(), hello);
    guest.watch(work);
    let view = guest.open_view(block, Some((80, 24)));
    guest.shows(view, "ready");
    guest.lease(block, Hold::Take, None).unwrap();
    on.two
        .until("theirs", |two| typed_by(two, block) == Some(false));
    let other = session(&mut Client::new(&on.server.socket()), "other");
    on.one.done(&Request::hide(block, other));
    guest.until("the end", |guest| guest.views[&view].end.is_some());
    assert_eq!(guest.views[&view].end, Some(EndWhy::BlockGone));
    let mut late = Client::new(&on.server.socket());
    late.watch(other);
    assert_eq!(typed_by(&late, block), None);
    on.two.type_in(on.second, "<free>");
    on.two.shows(on.second, "<free>");
}
