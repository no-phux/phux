//! Which block some words mean.

use phux_core::block::{Apart, Block, BlockKey, BlockRef, HostKey, Op, PlaceAt, Reach, Side, Why};
use phux_core::{Attrs, SessionKey, SessionLifetime, Stamp};
use phux_protocol::v2 as wire;
use phux_server::edge2::{Asker, Meant, No, Viewer, resolve};

use crate::facts;
use crate::host::{Host, is_shared, new_block, session};

/// `left | (above / below)`, in a session called `work`.
struct Desk {
    host: Host,
    session: SessionKey,
    left: BlockKey,
    above: BlockKey,
    below: BlockKey,
}

fn desk() -> Desk {
    let mut host = Host::new();
    let (session, blocks) = session(&mut host, "work", &[Reach::Granted]);
    let left = blocks[0];
    let mut open = |name: &str, block, side, reach| {
        let at = PlaceAt::Beside {
            block,
            side,
            share: None,
        };
        let block = Box::new(new_block(Some(name), reach, None));
        let done = host
            .ask(Op::Open {
                block,
                at,
                on: None,
            })
            .unwrap();
        done.applied.reply.blocks[0].block
    };
    let above = open("tests", left, Side::Right, Reach::Granted);
    let below = open("notes", above, Side::Below, Reach::OwnerOnly);
    Desk {
        host,
        session,
        left,
        above,
        below,
    }
}

const fn on(host: &Host, block: BlockKey) -> BlockRef {
    BlockRef {
        host: host.model.host(),
        block,
    }
}

impl Desk {
    fn ask(&self, words: &str, of: Option<BlockKey>, viewer: &Viewer<'_>) -> Result<Meant, No> {
        let asker = Asker {
            block: Some(on(&self.host, self.left)),
            viewer,
            here: "studio",
        };
        let of = of.map(|of| on(&self.host, of));
        resolve(words, of, &asker, &self.host.model)
    }

    fn find(&self, words: &str) -> Result<Vec<BlockKey>, String> {
        keys(self.ask(words, None, &Viewer::owner()))
    }
}

fn keys(meant: Result<Meant, No>) -> Result<Vec<BlockKey>, String> {
    let meant = meant.map_err(|no| no.refusal.reason)?;
    let Meant::Blocks(matches) = meant else {
        return Err("elsewhere".to_owned());
    };
    let blocks = matches.blocks.iter().map(|one| one.block.block);
    Ok(blocks
        .map(|key| BlockKey::from_bytes(*key.as_bytes()))
        .collect())
}

fn no(reason: &str) -> Result<Vec<BlockKey>, String> {
    Err(reason.to_owned())
}

#[test]
fn a_block_is_found_by_all_it_can_be_called() {
    let desk = desk();
    let row: &Block = desk.host.model.block(desk.above).unwrap();
    let number = format!("@{}", row.alias.0);
    let key = format!("^{}", row.key);
    for words in ["%tests", "tests", "studio/%tests", &number, &key] {
        assert_eq!(desk.find(words), Ok(vec![desk.above]), "{words}");
    }
    assert_eq!(desk.find("self"), Ok(vec![desk.left]));
    assert_eq!(desk.find("%nothing"), no("not_found"));
    assert_eq!(desk.find("#build"), no("not_found"));
    assert_eq!(desk.find("."), no("retired_target"));
    let parent = desk.ask("parent", None, &Viewer::owner()).unwrap_err();
    assert_eq!(parent.refusal.reason, "not_found");
    assert!(parent.message.contains("`starter`"), "{}", parent.message);
}

#[test]
fn a_direction_gives_every_block_there() {
    let desk = desk();
    assert_eq!(desk.find("right"), Ok(vec![desk.above, desk.below]));
    assert_eq!(desk.find("left"), no("nothing_there"));
    let of = |words, of| keys(desk.ask(words, Some(of), &Viewer::owner()));
    assert_eq!(of("left", desk.below), Ok(vec![desk.left]));
    assert_eq!(of("above", desk.below), Ok(vec![desk.above]));
    // `of` says where to look from, and a name looks nowhere.
    assert_eq!(of("%tests", desk.below), no("invalid_target"));
    assert_eq!(of("left", BlockKey::from_bytes([4; 16])), no("not_found"));
}

#[test]
fn a_guest_finds_only_what_it_can_see() {
    let desk = desk();
    let guest = Viewer::only(&|_| true, &is_shared);
    let find = |words: &str, of| keys(desk.ask(words, of, &guest));
    assert_eq!(find("right", None), Ok(vec![desk.above]));
    assert_eq!(find("%notes", None), no("not_found"));
    assert_eq!(find(&format!("^{}", desk.below), None), no("not_found"));
    assert_eq!(find("above", Some(desk.below)), no("not_found"));
    // What is in a session it can't see is as hidden as the session.
    let other = Viewer::only(&|_| false, &is_shared);
    let number = format!("@{}", desk.host.model.block(desk.above).unwrap().alias.0);
    for words in ["%tests", &number, "work", "work:main", "right"] {
        let none = if words == "right" {
            "nothing_there"
        } else {
            "not_found"
        };
        assert_eq!(keys(desk.ask(words, None, &other)), no(none), "{words}");
    }
}

/// Several blocks have the name, and the hidden one is not even counted.
#[test]
fn several_matches_name_no_hidden_block() {
    let mut desk = desk();
    let (above, below) = (desk.above, desk.below);
    let guest = Viewer::only(&|_| true, &is_shared);
    for block in [above, below] {
        let name = Some("work".to_owned());
        desk.host
            .ask(Op::BlockRename {
                block,
                name,
                apart: None,
            })
            .unwrap();
    }
    assert_eq!(keys(desk.ask("%work", None, &guest)), Ok(vec![above]));
    let both = desk.ask("work", None, &guest).unwrap_err();
    assert_eq!(both.refusal.reason, "several_match");
    assert_eq!(both.refusal.blocks.len(), 1);
    let told = format!("{both:?}");
    assert!(told.contains(&above.to_string()) && !told.contains(&below.to_string()));
}

/// A number behind a name would tell a guest that a hidden block has it.
#[test]
fn a_name_apart_counts_no_hidden_block() {
    let mut desk = desk();
    let (above, below) = (desk.above, desk.below);
    let guest = Viewer::only(&|_| true, &is_shared);
    let apart = |had: Option<&str>| {
        let had = had.map(str::to_owned);
        Some(Apart { had })
    };
    let mut called = |block, viewer: &Viewer<'_>, apart| {
        let name = Some("claude".to_owned());
        let op = Op::BlockRename { block, name, apart };
        let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
        let operation = desk.host.operation();
        let done = desk.host.send(operation, &op, viewer, &|_, _| true);
        done.unwrap();
        desk.host.model.block(block).unwrap().name.clone().unwrap()
    };
    assert_eq!(called(below, &Viewer::owner(), None), "claude");
    assert_eq!(called(above, &guest, apart(None)), "claude");
    // The owner sees both.
    assert_eq!(
        called(above, &Viewer::owner(), apart(Some("claude"))),
        "claude-2"
    );
}

/// A session is never turned into one of its blocks.
#[test]
fn what_is_no_block_is_said_and_not_guessed() {
    let mut desk = desk();
    assert_eq!(desk.find("work"), no("not_one_block"));
    assert_eq!(desk.find("work:main"), no("not_one_block"));
    assert_eq!(desk.find("work:other"), no("not_found"));
    assert_eq!(
        desk.find(&format!("^{}", desk.session)),
        no("not_one_block")
    );
    let tab = desk.host.model.tab_of(desk.left).unwrap().key;
    assert_eq!(desk.find(&format!("^{tab}")), no("not_one_block"));
    let name = Some("work".to_owned());
    let block = desk.below;
    desk.host
        .ask(Op::BlockRename {
            block,
            name,
            apart: None,
        })
        .unwrap();
    let both = desk.ask("work", None, &Viewer::owner()).unwrap_err();
    assert_eq!(both.refusal.reason, "several_match");
    assert_eq!(both.refusal.blocks.len(), 1);
    assert_eq!(desk.find("%work"), Ok(vec![desk.below]));
    let name = Some("tests".to_owned());
    desk.host
        .ask(Op::BlockRename {
            block,
            name,
            apart: None,
        })
        .unwrap();
    assert_eq!(desk.find("tests"), Ok(vec![desk.above, desk.below]));
}

#[test]
fn a_caller_nobody_confirmed_is_nowhere() {
    let desk = desk();
    let viewer = Viewer::owner();
    let asker = Asker {
        block: None,
        viewer: &viewer,
        here: "studio",
    };
    let find = |words, of| keys(resolve(words, of, &asker, &desk.host.model));
    for words in ["self", "starter", "right"] {
        assert_eq!(find(words, None), no("caller_unconfirmed"), "{words}");
    }
    let of = Some(on(&desk.host, desk.left));
    assert_eq!(find("right", of), Ok(vec![desk.above, desk.below]));
    assert_eq!(find("%tests", None), Ok(vec![desk.above]));
}

#[test]
fn the_starter_is_the_block_that_opened_it() {
    let mut desk = desk();
    assert_eq!(desk.find("starter"), no("not_found"));
    desk.host.asks = Some(desk.below);
    let at = PlaceAt::Stack { with: desk.above };
    let block = Box::new(new_block(Some("child"), Reach::Granted, None));
    let done = desk
        .host
        .ask(Op::Open {
            block,
            at,
            on: None,
        })
        .unwrap();
    let below = desk.below;
    desk.left = done.applied.reply.blocks[0].block;
    assert_eq!(desk.find("starter"), Ok(vec![below]));
    let guest = Viewer::only(&|_| true, &is_shared);
    let hidden = desk.ask("starter", None, &guest).unwrap_err();
    assert!(!format!("{hidden:?}").contains(&below.to_string()));
    // Behind another in its stack, it looks from where the stack is.
    assert_eq!(desk.find("below"), Ok(vec![below]));
}

#[test]
fn a_block_in_no_tab_has_nothing_beside_it() {
    let mut desk = desk();
    let at = PlaceAt::Detached {
        session: desk.session,
        why: Why::Hidden,
    };
    let block = desk.left;
    desk.host.ask(Op::Place { block, at }).unwrap();
    assert_eq!(desk.find("right"), no("self_has_no_place"));
    let of = keys(desk.ask("right", Some(desk.left), &Viewer::owner()));
    assert_eq!(of, no("no_place"));
}

#[test]
fn another_hosts_words_go_there_without_its_name() {
    let desk = desk();
    let meant = desk.ask("attic/%tests", None, &Viewer::owner()).unwrap();
    let there = Meant::Elsewhere {
        host: "attic".to_owned(),
        words: "%tests".to_owned(),
    };
    assert_eq!(meant, there);
    // A block of that host with the same key is another block.
    let of = BlockRef {
        host: HostKey::from_bytes([5; 16]),
        block: desk.below,
    };
    let viewer = Viewer::owner();
    let asker = Asker {
        block: Some(of),
        viewer: &viewer,
        here: "studio",
    };
    let found = keys(resolve("self", None, &asker, &desk.host.model));
    assert_eq!(found, no("not_found"));
}

/// Who comes without a list says at most a name, and gets the same session
/// that the list would have led it to.
#[test]
fn a_session_is_meant_by_its_name_or_by_who_is_in_it() {
    let mut host = Host::new();
    host.ask(Op::SessionCreate {
        name: "empty".to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: Attrs::default(),
        tabs: Vec::new(),
    })
    .unwrap();
    let owner = Viewer::owner();
    assert_eq!(host.moment().meant("", &owner, &[]), None);
    let empty = host.moment().meant("empty", &owner, &[]);
    assert!(empty.is_some());

    host.now += 10;
    let (old, _) = session(&mut host, "old", &[Reach::OwnerOnly]);
    host.now += 10;
    let (new, _) = session(&mut host, "new", &[Reach::Granted]);
    assert_eq!(host.moment().meant("", &owner, &[]), Some(old));
    assert_eq!(host.moment().meant("new", &owner, &[]), Some(new));
    assert_eq!(host.moment().meant("none", &owner, &[]), None);

    let mut line = facts::client_line(1, false);
    line.session = Some(wire::SessionKey::from_bytes(*new.as_bytes()));
    let _ = host.live.client(line);
    assert_eq!(host.moment().meant("", &owner, &[]), Some(new));

    // Where this person was last goes before what anybody shows.
    let shown = [(new, Stamp(1)), (old, Stamp(2)), (empty.unwrap(), Stamp(3))];
    assert_eq!(host.moment().meant("", &owner, &shown), Some(old));

    // A guest has what it may see of them, and hears of nothing else.
    let is_new = |key| key == new;
    let guest = Viewer::only(&is_new, &is_shared);
    assert_eq!(host.moment().meant("", &guest, &[]), Some(new));
    assert_eq!(host.moment().meant("old", &guest, &[]), None);
    let is_old = |key| key == old;
    let elsewhere = Viewer::only(&is_old, &is_shared);
    assert_eq!(host.moment().meant("", &elsewhere, &[]), None);
}
