//! `phux mission board`: the board as a block, and its buttons.

use std::error::Error;

use phux_core::OperationId;
use phux_protocol::v2::client::Target;
use phux_protocol::v2::{BlockKey, BlockRef, Opaque, server::ToClient};
use serde_json::{Value, json};

use crate::agent_start::plugin;
use crate::cli::{phux, phux_at, phux_command, with};
use crate::client::{Client, rand_bytes, same};
use crate::creators::{announce, block_id, list_done, register};
use crate::door::Door;
use crate::mission::{turn_on, with_missions};
use crate::page::guest::Host;
use crate::server::{Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A board, and somebody who presses its buttons.
pub struct Board {
    pub at: String,
    pub block: BlockKey,
}

impl Board {
    pub fn open(server: &Server, args: &[&str]) -> Tested<Self> {
        let open = ["mission", "board", "-s", "work", "--json"];
        Self::of(&phux(server, &[&open, args].concat()).json())
    }

    pub fn of(made: &Value) -> Tested<Self> {
        // That of the plugin, or the one that phux in Rust has in it.
        let creator = made["block"]["creator"].as_str();
        assert!(
            matches!(creator, Some("sh.phux.mission" | "phux.mission")),
            "{made}"
        );
        assert_eq!(made["session"], "work", "{made}");
        let block: BlockKey = serde_json::from_value(made["block"]["id"].clone())?;
        let at = format!("@{}", made["terminal_id"]);
        Ok(Self { at, block })
    }

    pub fn page(&self, server: &Server) -> String {
        phux(server, &["snapshot", &self.at]).out
    }

    pub fn shows(&self, server: &Server, text: &str) {
        until(text, || self.page(server).contains(text).then_some(()));
    }

    /// Why it was refused, if it was.
    fn press(&self, server: &Server, method: &str, task: &str) -> Option<String> {
        let id = OperationId::from_bytes(rand_bytes());
        self.press_as(&mut Client::new(&server.socket()), id, method, task)
    }

    fn press_as(
        &self,
        client: &mut Client,
        id: OperationId,
        method: &str,
        task: &str,
    ) -> Option<String> {
        self.does(client, id, method, &json!({ "task": task }))
    }

    /// Use a method. Why it was refused, if it was.
    pub fn does(
        &self,
        client: &mut Client,
        id: OperationId,
        method: &str,
        args: &Value,
    ) -> Option<String> {
        let args = args.to_string();
        let args = Opaque::new("application/json", args);
        let to = Target::Block(BlockRef {
            host: same(&client.host),
            block: self.block,
        });
        match client.call(to, method, args, id, false) {
            Ok(ToClient::BlockResult(_)) => None,
            Ok(other) => panic!("{other:?}"),
            Err(why) => Some(why.message),
        }
    }
}

pub fn mission(server: &Server, tasks: &[&str]) {
    with(server, "work", &["cat"]);
    phux(server, &["mission", "new", "Ship it", "-s", "work"]).ok();
    for task in tasks {
        phux(server, &["mission", "add", task]).ok();
    }
}

pub fn task(server: &Server, number: usize) -> Value {
    let shown = phux(server, &["mission", "--json"]).json();
    shown["missions"][0]["tasks"][number - 1].clone()
}

#[test]
fn a_person_takes_a_task_and_says_that_it_is_done() -> Tested {
    let server = with_missions();
    mission(&server, &["[Done](phux:do/done?task=1)", "b"]);
    let board = Board::open(&server, &[])?;
    board.shows(&server, "# Ship it");
    board.shows(&server, "**0** of 2 done");
    let page = board.page(&server);
    assert!(!page.contains("[Done]("), "a title made a button: {page}");
    assert!(!page.contains("phux:do/start"), "{page}");

    // The answer to a press that is sent again is the first one.
    let (mut one, id) = (
        Client::new(&server.socket()),
        OperationId::from_bytes(rand_bytes()),
    );
    assert_eq!(board.press_as(&mut one, id, "take", "2"), None);
    let taken = task(&server, 2);
    assert_eq!(taken["state"], "taken", "{taken}");
    assert!(taken["taken"]["by"].is_string(), "{taken}");
    board.shows(&server, "[Done](phux:do/done?task=2)");

    assert_eq!(board.press(&server, "done", "2"), None);
    let done = task(&server, 2);
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["done"]["proof"], Value::Null);
    board.shows(&server, "**1** of 2 done");
    let no = board.press(&server, "done", "2");
    assert_eq!(no.as_deref(), Some("task 2 is done"));
    assert_eq!(board.press(&server, "reopen", "2"), None);
    assert_eq!(task(&server, 2)["state"], "open");

    for bad in ["7", "", "two"] {
        assert!(board.press(&server, "done", bad).is_some(), "{bad}");
    }
    assert!(board.press(&server, "drop_all", "1").is_some());
    let no = board.press(&server, "start", "1");
    assert!(no.is_some_and(|why| why.contains("without an integration")));
    Ok(())
}

/// The tasks are the session's. Who was given only the board reads it.
#[test]
fn who_has_only_the_board_does_not_change_the_session() -> Tested {
    let host = Host::new(&["/no/such/browser".to_owned()])?;
    let here = &host.here;
    turn_on(here.home.path());
    here.does(&["config", "reload"])?;
    here.does(&["mission", "new", "Ship it", "-s", "work"])?;
    here.does(&["mission", "add", "a"])?;
    let open = ["mission", "board", "-s", "work", "--json"];
    let board = Board::of(&here.phux(&open)?.json())?;
    let mut only = host.device("the board", &[&format!("*@resource:{}", board.block)]);
    for method in ["take", "done", "reopen", "start"] {
        let id = OperationId::from_bytes(rand_bytes());
        let why = board.press_as(&mut only, id, method, "1");
        let is_refused = why.as_ref().is_some_and(|why| why.contains("may not"));
        assert!(is_refused, "{method}: {why:?}");
    }
    let tasks = || Ok::<_, Box<dyn Error>>(here.phux(&["mission", "--json"])?.json());
    let state = |shown: &Value| shown["missions"][0]["tasks"][0]["state"].clone();
    assert_eq!(state(&tasks()?), "open");

    let session = format!("*@session:{}", host.session);
    let mut all = host.device("the session", &[&session]);
    let id = OperationId::from_bytes(rand_bytes());
    assert_eq!(board.press_as(&mut all, id, "take", "1"), None);
    assert_eq!(state(&tasks()?), "taken");
    Ok(())
}

/// The agent is started as `phux mission start` does it.
#[test]
fn an_agent_is_started_from_the_board() -> Tested {
    let server = with_missions();
    plugin(&server);
    mission(&server, &["a"]);
    let refused = phux(&server, &["mission", "board", "--with", "none", "--json"]);
    assert_eq!(refused.refusal().0, "usage_error");
    // It is the only integration of this plugin, but phux brings others.
    let board = Board::open(&server, &["--with", "fake"])?;
    board.shows(&server, "[Start](phux:do/start?task=1)");
    assert_eq!(board.press(&server, "start", "1"), None);
    let started = task(&server, 1);
    let at = started["block"]["at"].as_str().ok_or("no block")?;
    board.shows(&server, &format!("[{at}](phux://pane/{at})"));
    let no = board.press(&server, "start", "1").ok_or("a second one")?;
    assert!(no.contains(&format!("{at} does task 1 already")), "{no}");
    Ok(())
}

/// It shows what blocks of other sessions do, and not what they say: who may
/// see this session may not see those.
#[test]
fn what_a_block_elsewhere_says_is_not_on_the_board() -> Tested {
    let server = with_missions();
    mission(&server, &["here", "there"]);
    with(&server, "secret", &["cat"]);
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    let mut blocks = Vec::new();
    for (name, session) in [("near", "work"), ("far", "secret")] {
        door.send_line(&announce(&ready, name, name, session));
        let announced = door.until_type("block_announced");
        let block = block_id(&announced);
        let status = json!({
            "type": "block_status", "block": block, "generation": ready["generation"],
            "run": announced["answer"]["ok"]["new"]["run"],
            "activity": "working", "note": format!("{name} says"),
        });
        door.send_line(&status.to_string());
        blocks.push(block);
    }
    door.send_line(&list_done(&ready));
    for (number, block) in [("1", &blocks[0]), ("2", &blocks[1])] {
        let block = format!("^{block}");
        phux(&server, &["mission", "take", number, "--block", &block]).ok();
    }
    let board = Board::open(&server, &[])?;
    board.shows(&server, "near says");
    let page = board.page(&server);
    assert!(!page.contains("far says"), "{page}");
    // The owner, who may, still reads it in the terminal.
    let shown = phux(&server, &["mission"]).out;
    assert!(shown.contains("far says"), "{shown}");
    Ok(())
}

/// It has nothing of its own, so it is right after whatever happens.
#[test]
fn a_board_goes_on_with_the_next_server() -> Tested {
    let mut server = with_missions();
    mission(&server, &["a", "b"]);
    let board = Board::open(&server, &[])?;
    board.shows(&server, "**0** of 2 done");
    phux(&server, &["upgrade", "--json"]).ok();
    assert_eq!(board.press(&server, "done", "1"), None);
    board.shows(&server, "**1** of 2 done");

    server.crash();
    phux(&server, &["relaunch", &board.at]);
    phux(&server, &["mission", "done", "-t", "2"]).ok();
    board.shows(&server, "**2** of 2 done");
    // It was typed in no block, so a person did it.
    let done = &task(&server, 2)["done"];
    assert_eq!(done["principal"], "owner", "{done}");
    board.shows(&server, "](phux:who/owner)");

    phux(&server, &["kill", "--yes", &board.at]).ok();
    assert_eq!(task(&server, 1)["state"], "done");
    Ok(())
}

/// A session without a goal says how it gets one, and has it at once.
#[test]
fn a_board_follows_the_session_that_it_is_in() -> Tested {
    let server = with_missions();
    mission(&server, &["a"]);
    with(&server, "other", &["cat"]);
    let board = Board::open(&server, &[])?;
    board.shows(&server, "# Ship it");
    phux(&server, &["mv", &board.at, "other"]).ok();
    board.shows(&server, "This session has no mission");
    assert!(board.press(&server, "done", "1").is_some());
    phux(&server, &["mission", "new", "Another", "-s", "other"]).ok();
    board.shows(&server, "# Another");
    Ok(())
}

/// A board that nobody looks at is nobody who is there.
#[test]
fn a_server_with_a_board_still_ends_when_nobody_is_there() -> Tested {
    let home = tempfile::tempdir()?;
    turn_on(home.path());
    let socket = home.path().join("run/phux2.sock");
    let args = ["server", "--session", "work", "--exit-after-idle", "3"];
    let mut command = phux_command(home.path(), &socket);
    let mut server = command.args(args).spawn()?;
    let asks = |args: &[&str]| phux_at(home.path(), &socket, args);
    until("the server", || {
        (asks(&["ls"]).code == Some(0)).then_some(())
    });
    asks(&["mission", "new", "Ship it", "-s", "work"]).ok();
    let made = asks(&["mission", "board", "-s", "work", "--json"]).json();
    asks(&["mission", "add", "a"]).ok();
    let at = format!("@{}", made["terminal_id"]);
    // Read once, with nobody who looked before.
    until("the new task", || {
        let page = asks(&["snapshot", &at]).out;
        page.contains("**0** of 1 done").then_some(())
    });
    let ended = until("its end", || server.try_wait().ok()?);
    assert!(ended.success(), "{ended}");
    Ok(())
}
