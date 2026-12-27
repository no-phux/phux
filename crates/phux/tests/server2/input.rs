//! Keys, pastes and the pointer as events, and whose size a block has.

use phux_client_core::blocks::{Holder, OpenTab, Request};
use phux_core::block::{BlockKey, RunState};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::client::Hold;

use crate::cli::phux;
use crate::client::Client;
use crate::life::{command, made, session, state};
use crate::server::Server;

pub fn key(key: PhysicalKey, mods: ModSet, text: Option<char>) -> InputEvent {
    InputEvent::Key(KeyEvent {
        action: KeyAction::Press,
        key,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: text.map(String::from),
        unshifted_codepoint: text.map(u32::from),
    })
}

/// A program that shows what it gets, after asking for it with `modes`.
fn shows_input(client: &mut Client, modes: &str) -> StreamId {
    let session = session(client, "work");
    let script = format!("stty raw -echo; printf '{modes}ready'; exec cat -v");
    let opening = command(&["/bin/sh", "-c", &script]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    client.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    view
}

/// Many keys at once, more than a terminal takes at a time, and none is lost
/// when the program does not read them at first.
#[test]
fn a_burst_of_keys_arrives_whole() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = "stty raw -echo; printf ready; sleep 0.3; head -c 3000 | tr -d x | wc -c";
    let opening = command(&["/bin/sh", "-c", script]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    for at in 0..3000 {
        let letter = if at % 3 == 0 { 'y' } else { 'x' };
        let named = if letter == 'y' {
            PhysicalKey::Y
        } else {
            PhysicalKey::X
        };
        client.event_in(view, &key(named, ModSet::empty(), Some(letter)));
    }
    client.shows(view, "1000");
}

/// Only the terminal knows which modes its program is in.
#[test]
fn events_are_written_as_the_program_wants_them() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let view = shows_input(&mut client, r"\033[?1h\033[?2004h\033[?1000h\033[?1006h");
    client.event_in(view, &key(PhysicalKey::ArrowUp, ModSet::empty(), None));
    client.shows(view, "^[OA");
    // Bytes and events keep their order.
    client.type_in(view, "<1>");
    client.event_in(view, &key(PhysicalKey::C, ModSet::CTRL, Some('c')));
    client.type_in(view, "<2>");
    client.shows(view, "<1>^C<2>");
    let paste = PasteEvent {
        trust: PasteTrust::Trusted,
        data: b"pasted".to_vec(),
    };
    client.event_in(view, &InputEvent::Paste(paste));
    client.shows(view, "^[[200~pasted^[[201~");
    client.event_in(view, &click());
    client.shows(view, "^[[<0;1;1M");
    assert!(client.refused.is_empty(), "{:?}", client.refused);
}

#[test]
fn a_program_that_did_not_ask_gets_no_pointer() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let view = shows_input(&mut client, "");
    client.event_in(view, &key(PhysicalKey::ArrowUp, ModSet::empty(), None));
    client.shows(view, "^[[A");
    client.event_in(view, &click());
    client.type_in(view, "after");
    client.shows(view, "^[[Aafter");
    assert!(client.refused.is_empty(), "{:?}", client.refused);
}

pub const fn click() -> InputEvent {
    InputEvent::Mouse(MouseEvent {
        action: MouseAction::Press,
        button: MouseButton::Left,
        mods: ModSet::empty(),
        x: 0.0,
        y: 0.0,
    })
}

fn size(client: &Client, block: BlockKey) -> Option<(u32, bool, bool)> {
    let live = client.mirror.view()?.live_of(block)?;
    let size = live.size.as_ref()?;
    let is_ours = matches!(live.sized_by(Some(client.id)), Holder::Us);
    Some((size.size.width, is_ours, size.pinned))
}

/// Wait until it is so for both. It is told which one it looks at.
fn both(one: &mut Client, two: &mut Client, what: &str, so: impl Fn(&Client, bool) -> bool) {
    one.until(what, |one| so(one, false));
    two.until(what, |two| so(two, true));
}

#[test]
fn a_size_is_claimed_pinned_and_given_up() {
    let server = Server::new();
    let mut one = Client::new(&server.socket());
    let session = session(&mut one, "work");
    let mut two = Client::new(&server.socket());
    two.watch(session);
    let cat = command(&["/bin/cat"]);
    let block = made(&one.done(&Request::open_tab(session, None, &OpenTab::of(cat))));
    // One that shows nothing has no size to give.
    let no = two.claim(block, Hold::Take).unwrap_err();
    assert_eq!(no.refusal.unwrap().reason, "not_shown");
    let first = one.open_view(block, Some((70, 20)));
    two.open_view(block, Some((90, 30)));
    both(&mut one, &mut two, "the first one's", |client, is_two| {
        size(client, block) == Some((70, !is_two, false))
    });
    two.claim(block, Hold::Pin).unwrap();
    one.type_in(first, "a\n");
    one.shows(first, "a");
    both(
        &mut one,
        &mut two,
        "pinned, whoever types",
        |client, is_two| size(client, block) == Some((90, is_two, true)),
    );
    two.claim(block, Hold::Unpin).unwrap();
    one.type_in(first, "b\n");
    both(&mut one, &mut two, "whoever types", |client, is_two| {
        size(client, block) == Some((70, !is_two, false))
    });
    two.claim(block, Hold::Take).unwrap();
    two.until("taken", |two| size(two, block) == Some((90, true, false)));
    two.claim(block, Hold::Release).unwrap();
    two.until("given up", |two| {
        size(two, block) == Some((70, false, false))
    });
}

/// Of a window that was all but closed. What a client claims is meant so.
#[test]
fn a_size_that_nothing_can_be_read_in_goes_with_its_view() {
    let server = Server::new();
    let mut looks = Client::new(&server.socket());
    let session = session(&mut looks, "work");
    let cat = command(&["/bin/cat"]);
    let block = made(&looks.done(&Request::open_tab(session, None, &OpenTab::of(cat))));
    let has = |width| move |client: &Client| size(client, block).is_some_and(|now| now.0 == width);
    let leaves = |shown: (u32, u32), claims: bool, looks: &mut Client| {
        let mut other = Client::new(&server.socket());
        other.open_view(block, Some(shown));
        if claims {
            other.claim(block, Hold::Take).unwrap();
        }
        looks.until("shown", has(shown.0));
    };
    let left = |client: &Client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        live.and_then(|live| live.size.as_ref())
            .is_some_and(|size| size.owner.is_none())
    };
    for (shown, claims, stays) in [
        ((3, 1), false, 80),
        ((70, 20), false, 70),
        ((3, 1), false, 70),
        ((3, 1), true, 3),
    ] {
        leaves(shown, claims, &mut looks);
        looks.until("nobody shows it", left);
        assert!(has(stays)(&looks), "{shown:?} {:?}", size(&looks, block));
    }
}

/// The block goes back to the size it had also in the server after an upgrade.
#[test]
fn an_upgrade_keeps_the_size_a_block_goes_back_to() {
    let server = Server::new();
    let mut desk = Client::new(&server.socket());
    let session = session(&mut desk, "work");
    let cat = command(&["/bin/cat"]);
    let block = made(&desk.done(&Request::open_tab(session, None, &OpenTab::of(cat))));
    let has = |width, is_ours| {
        move |client: &Client| size(client, block) == Some((width, is_ours, false))
    };
    desk.open_view(block, Some((120, 40)));
    desk.until("the desk's", has(120, true));
    drop(desk);
    let upgraded = phux(&server, &["upgrade", "--json"]);
    assert_eq!(upgraded.code, Some(0), "{upgraded:?}");

    let mut looks = Client::new(&server.socket());
    looks.watch(session);
    let mut tiny = Client::new(&server.socket());
    tiny.open_view(block, Some((3, 1)));
    looks.until("shown", has(3, false));
    drop(tiny);
    looks.until("as before", has(120, false));
}

/// A phone beside a desk: the desk isn't squeezed, whoever comes or types.
#[test]
fn a_view_that_gives_way_sizes_a_block_only_while_it_is_alone() {
    let server = Server::new();
    let mut phone = Client::new(&server.socket());
    let session = session(&mut phone, "work");
    let cat = command(&["/bin/cat"]);
    let block = made(&phone.done(&Request::open_tab(session, None, &OpenTab::of(cat))));
    let typed = phone.open_view_beside(block, Some((40, 50)));
    let has = |wanted| move |client: &Client| size(client, block) == Some(wanted);
    phone.until("alone", has((40, true, false)));

    let mut desk = Client::new(&server.socket());
    let view = desk.open_view(block, Some((90, 30)));
    phone.until("the desk's", has((90, false, false)));
    phone.type_in(typed, "from the phone\n");
    desk.shows(view, "from the phone");
    phone.shows(typed, "from the phone");
    assert!(has((90, false, false))(&phone), "typing changes no size");

    phone.claim(block, Hold::Take).unwrap();
    phone.until("claimed", has((40, true, false)));
    phone.claim(block, Hold::Release).unwrap();
    phone.until("the desk's again", has((90, false, false)));
    // One that says only later how large it is gives way too.
    let mut late = Client::new(&server.socket());
    let view = late.open_view_beside(block, None);
    late.resize(view, 30, 20);
    late.type_in(view, "from another\n");
    phone.shows(typed, "from another");
    assert!(
        has((90, false, false))(&phone),
        "nor does a size that comes later"
    );
    drop((desk, late));
    phone.until("alone again", has((40, true, false)));
}
