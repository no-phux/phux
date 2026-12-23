//! What a 1.x server says, as blocks.

use phux_client_core::blocks::compat1::Compat1;
use phux_client_core::blocks::{
    Activity, Holder, Mirror, Port as _, Request, Rules, SessionView, State, card, rows, title,
};
use phux_core::block::{Home, Place, RunState, Why};
use phux_core::{EntryRef, ExitPolicy, Group, LayoutNode, ResourceKind, Stamp};
use phux_protocol::ids::{ClientId, ResourceId, WindowId};
use phux_protocol::wire::frame::{
    AgentEvent, OrgFilter, RESOURCE_AGENT_KEY, RESOURCE_SIZED_BY_KEY,
};
use phux_protocol::wire::info::ResourceInfo;

use crate::client::{Client, block, new_server};
use crate::server::Server;

/// The server works these out the same way, and so does the conversion.
#[test]
fn a_tab_keeps_its_key_when_the_server_is_updated() {
    let mut server = Server::new();
    let work = server.session("work");
    server.pane(work);
    server.arrange(work, |groups| groups[0].id = [1; 16]);
    let one = Client::new(&server, work, 1);
    let key = one.view().tabs().next().unwrap().key;
    let mut hash = sha2_256(b"phux 1.x tab\0", work.as_bytes());
    hash.truncate(16);
    assert_eq!(key.as_bytes().as_slice(), hash);
}

fn sha2_256(start: &[u8], session: &[u8]) -> Vec<u8> {
    use sha2::Digest as _;
    let mut hash = sha2::Sha256::new();
    hash.update(start);
    hash.update(session);
    hash.update([0]);
    hash.update([1; 16]);
    hash.finalize().to_vec()
}

#[test]
fn an_agent_is_listed_beside_the_terminal_it_runs_in() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let a = server.pane(work);
    let agent = server.make(
        work,
        ResourceKind::AgentSession,
        Some(a),
        None,
        ExitPolicy::Remove,
    );
    let mut one = Client::new(&server, work, 1);
    let mut info = ResourceInfo::new(server.handle(agent), WindowId::new(1), 0, 0);
    info.kind = phux_protocol::ids::ResourceKind::AgentSession;
    info.parent = Some(server.handle(a));
    one.compat.info(&info);
    one.hear();
    one.matches_a_fresh_read();
    let row = one.view().block(block(agent)).unwrap();
    assert_eq!(row.bound_to, Some(block(a)));
    assert_eq!(row.runs_in.unwrap().block, block(a));
    assert!(row.facts.converses && row.facts.needs_binding);
    assert_eq!(rows(one.view()).len(), 2);
    let place = one.view().place(block(agent)).unwrap();
    assert!(matches!(place, Place::Detached(why) if why.why == Why::NotPlaced.into()));

    // 1.x may keep it in another session than its terminal.
    let away = server.make(
        play,
        ResourceKind::AgentSession,
        Some(a),
        None,
        ExitPolicy::Remove,
    );
    info.id = server.handle(away);
    one.compat.info(&info);
    one.sync(&server);
    one.matches_a_fresh_read();
    let row = one.view().block(block(away)).unwrap();
    assert_eq!((row.session, row.bound_to), (work, Some(block(a))));

    // It goes where its terminal goes, which is how 2.0 has it.
    let to = phux_core::block::PlaceAt::NewTab {
        session: play,
        index: None,
        name: None,
    };
    one.does(&mut server, &Request::place(block(a), to));
    assert_eq!(one.view().blocks().count(), 0);
}

#[test]
fn a_pane_that_ended_a_pane_nobody_placed_and_one_of_another_host() {
    let mut server = Server::new();
    let work = server.session("work");
    let kind = ResourceKind::Terminal;
    let placed = Some(phux_core::CreatePlacement::NewGroup);
    let ended = server.make(work, kind, None, placed, ExitPolicy::Retain);
    let loose = server.make(work, kind, None, None, ExitPolicy::Remove);
    server.exits(ended, 3);
    server.arrange(work, |groups| {
        let far = phux_core::EntryTarget::Satellite {
            host: "studio".to_owned(),
            id: 4,
        };
        groups.push(Group {
            locked: false,
            id: [3; 16],
            name: None,
            tree: LayoutNode::Leaf(EntryRef::new([5; 16], far)),
        });
    });
    let mut one = Client::new(&server, work, 1);
    let far = one.tabs()[1][0];
    assert_eq!(one.tabs(), [vec![block(ended)], vec![far]]);
    let run = one.view().block(block(ended)).unwrap().run.clone().unwrap();
    assert_eq!((run.state, run.agrees()), (RunState::Ended, true));
    let State::Ended(Some(how)) = card(one.view(), block(ended)).state else {
        panic!("not ended");
    };
    assert_eq!(how, phux_core::block::Outcome::Exited { code: 3 });
    assert_eq!(one.compat.handle(block(ended)), None);
    assert!(one.view().block(block(loose)).unwrap().detached.is_some());
    let row = one.view().block(far).unwrap();
    assert!(matches!(&row.home, Home::Unmatched { host_name, old_id: 4 } if host_name == "studio"));

    // It still has a handle, and says things.
    let pane = one.compat.handle(far).unwrap();
    assert!(matches!(&pane, ResourceId::Satellite { id: 4, .. }));
    assert_eq!(one.compat.block_of(&pane), Some(far));
    let said = "far".to_owned();
    one.compat
        .event(&pane, &AgentEvent::TitleChanged { title: said });
    one.hear();
    one.matches_a_fresh_read();
    assert_eq!(title(one.view(), far), "far");
}

#[test]
fn what_is_true_now_comes_from_events_metadata_and_the_snapshot() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let pane = server.handle(a);
    let live = |one: &Client| one.view().live_of(block(a)).unwrap().clone();
    let mut info = ResourceInfo::new(pane.clone(), WindowId::new(1), 80, 24);
    info.title = Some("vim".to_owned());
    info.cwd = Some("/tmp".to_owned());
    info.input_holder = Some(ClientId::new(2));
    one.compat.info(&info);
    let sized = br#"{"client":1,"client_name":"phux-tui/1.2"}"#;
    one.compat
        .metadata(&pane, RESOURCE_SIZED_BY_KEY, Some(sized));
    let working = br#"{"name":"claude","state":"working"}"#;
    one.compat
        .metadata(&pane, RESOURCE_AGENT_KEY, Some(working));
    one.hear();
    one.matches_a_fresh_read();
    let now = live(&one);
    assert_eq!(now.sized_by(one.compat.client()), Holder::Us);
    assert!(matches!(now.typed_by(Some(1)), Holder::Other(who) if who.id == 2));
    let size = now.size.unwrap().size;
    assert_eq!((size.width, size.height), (80, 24));
    let status = now.status.unwrap();
    assert_eq!(status.directory.as_deref(), Some("/tmp"));
    assert_eq!(status.activity, Activity::Working.into());

    let view = one.view().view();
    one.compat.resized(&pane, 100, 30);
    one.compat.metadata(&pane, RESOURCE_AGENT_KEY, None);
    one.hear();
    let now = live(&one);
    assert_eq!(now.size.unwrap().size.width, 100);
    assert_eq!(now.status.unwrap().activity, Activity::Unknown.into());
    // None of it is stored, so none of it counts as such.
    assert_eq!(one.view().view(), view);
    let rules = Rules {
        shared_dividers: false,
        one_size_owner: false,
    };
    assert_eq!(one.compat.rules(), rules);
}

#[test]
fn nothing_is_shown_before_its_layout_was_read() {
    let mut server = Server::new();
    let work = server.session("work");
    server.pane(work);
    let mut compat = Compat1::new();
    compat.connected(new_server());
    assert!(compat.read(work).is_none());
    compat.records(OrgFilter::All, &server.page(OrgFilter::All));
    assert!(compat.read(work).is_none());
    let missing = compat.missing();
    assert_eq!(missing.len(), server.org.sessions().count());
    // The lists need no layout to count.
    let host = compat.read_host().unwrap();
    let mut lines = host.sessions.iter();
    let line = lines.find(|line| line.session.key == work).unwrap();
    assert_eq!(line.blocks, 1);
    for key in missing {
        compat.arrangement(server.arrangement(key).unwrap());
    }
    let mut mirror: Mirror<SessionView> = Mirror::new();
    let _ = mirror.read(compat.read(work).unwrap());
    assert_eq!(mirror.view().unwrap().blocks().count(), 1);
}

#[test]
fn a_reconnect_goes_on_where_it_was() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let pane = server.handle(a);
    let named = |title: &str| AgentEvent::TitleChanged {
        title: title.to_owned(),
    };
    for n in 0..20 {
        one.compat.event(&pane, &named(&n.to_string()));
        one.hear();
    }
    one.compat.lost();
    let request = Request::hide(block(a), work);
    let operation = one.operation();
    assert!(one.compat.send(operation, &request).is_err());
    let b = server.pane(work);
    one.compat.clock(Stamp(5));
    one.compat.connected(new_server());
    let _ = one.mirror.missed();
    let _ = one.host.missed();
    one.fetch(&server);
    one.read();
    one.compat.event(&pane, &named("later"));
    one.hear();
    one.matches_a_fresh_read();
    assert_eq!(one.tabs(), [vec![block(a)], vec![block(b)]]);
}

#[test]
fn a_record_in_a_session_that_is_read_alone_moves_with_its_facts() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let mut other = Client::new(&server, play, 2);
    let pane = server.handle(a);
    let title = "vim".to_owned();
    one.compat.event(&pane, &AgentEvent::TitleChanged { title });
    one.hear();
    let to = phux_core::block::PlaceAt::NewTab {
        session: play,
        index: None,
        name: None,
    };
    other.does(&mut server, &Request::place(block(a), to));
    for session in [work, play] {
        let filter = OrgFilter::Session(crate::words::session(session));
        one.compat.records(filter, &server.page(filter));
    }
    one.hear();
    let left = one.view().left().last().unwrap();
    let why = phux_client_core::blocks::LeftWhy::Moved { to: Some(play) };
    assert_eq!(left.why, why.into());
    let read = one.compat.read(play).unwrap();
    let status = read.blocks[0].live.status.as_ref().unwrap();
    assert_eq!(status.title.as_deref(), Some("vim"));
}
