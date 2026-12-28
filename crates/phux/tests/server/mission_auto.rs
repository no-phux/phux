//! `phux mission auto`: the board starts the next task by itself.

use std::error::Error;
use std::fs;

use phux_core::OperationId;
use phux_protocol::v2::DataAt;
use serde_json::{Value, json};

use crate::agent_start::{plugin, plugin_in};
use crate::cli::phux;
use crate::client::{Client, rand_bytes, same};
use crate::data::write_at;
use crate::mission_board::{Board, mission, task};
use crate::page::guest::Host;
use crate::server::{Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A mission with these tasks, and a board that can start the agent `fake`.
fn begin(tasks: &[&str]) -> Tested<(Server, Board)> {
    let server = Server::new();
    plugin(&server);
    mission(&server, tasks);
    let board = Board::open(&server, &["--with", "fake"])?;
    Ok((server, board))
}

/// Have the agent run this instead.
fn agent_runs(server: &Server, line: &str) -> Tested {
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let was = fs::read_to_string(&template)?;
    fs::write(&template, was.replace("echo it-runs; read line", line))?;
    Ok(())
}

fn is_begun(server: &Server, number: usize) {
    until("it is started", || {
        let block = task(server, number)["block"]["at"].is_string();
        block.then_some(())
    });
}

fn done(server: &Server, number: &str) {
    phux(server, &["mission", "done", "-t", number]).ok();
}

fn press(board: &Board, client: &mut Client, method: &str, args: &Value) -> Option<String> {
    let id = OperationId::from_bytes(rand_bytes());
    board.does(client, id, method, args)
}

/// What the buttons of this page carry, so that they mean what was seen.
fn print_on(page: &str) -> Option<String> {
    let (_, from) = page.split_once("&print=")?;
    Some(from.chars().take_while(char::is_ascii_hexdigit).collect())
}

#[test]
fn the_next_task_starts_when_one_is_done() -> Tested {
    let (server, board) = begin(&["a", "b", "c"])?;
    board.shows(&server, "[Start the next by itself](phux:do/auto?most=1");
    assert_eq!(task(&server, 1)["state"], "open", "it is off at first");
    let on = phux(&server, &["mission", "auto", "1", "--json"]).json();
    assert_eq!(on["auto"], json!({ "most": 1, "tasks": [1, 2, 3] }));
    is_begun(&server, 1);
    board.shows(&server, "1 at once: next 2, 3. [Stop](phux:do/auto_off)");
    // What the owner adds is in it.
    phux(&server, &["mission", "add", "d"]).ok();
    board.shows(&server, "next 2, 3, 4.");
    assert_eq!(task(&server, 2)["state"], "open", "one at once");
    done(&server, "1");
    is_begun(&server, 2);

    phux(&server, &["mission", "auto", "off"]).ok();
    done(&server, "2");
    board.shows(&server, "[Start the next by itself]");
    assert_eq!(task(&server, 3)["state"], "open");
    for wrong in ["0", "33", "many"] {
        let no = phux(&server, &["mission", "auto", wrong, "--json"]);
        assert_eq!(no.refusal().0, "usage_error");
    }
    Ok(())
}

/// Not one after another into the same failure.
#[test]
fn the_first_agent_that_fails_stops_it() -> Tested {
    let (server, board) = begin(&["a", "b", "c"])?;
    agent_runs(&server, "exit 3")?;
    phux(&server, &["mission", "auto", "3"]).ok();
    board.shows(&server, "[Stopped](phux:as/bad): task 1 ");
    board.shows(&server, "[Go on](phux:do/auto?most=3");
    assert_eq!(task(&server, 2)["state"], "open");
    assert_eq!(task(&server, 3)["state"], "open");
    Ok(())
}

#[test]
fn it_goes_on_after_an_upgrade_and_not_after_a_restart() -> Tested {
    let (mut server, board) = begin(&["a", "b", "c"])?;
    phux(&server, &["mission", "auto", "1"]).ok();
    is_begun(&server, 1);
    phux(&server, &["upgrade", "--json"]).ok();
    board.shows(&server, "1 at once: next 2, 3.");
    done(&server, "1");
    is_begun(&server, 2);

    server.crash();
    board.shows(&server, "the server restarted. [Go on](phux:do/auto?most=1");
    done(&server, "2");
    board.shows(&server, "**2** of 3 done");
    assert_eq!(task(&server, 3)["state"], "open");
    let args = json!({ "most": "1", "print": print_on(&board.page(&server)) });
    let mut owner = Client::new(&server.socket());
    assert_eq!(press(&board, &mut owner, "auto", &args), None);
    is_begun(&server, 3);
    Ok(())
}

#[test]
fn one_of_two_boards_does_it() -> Tested {
    let (server, first) = begin(&["a", "b", "c"])?;
    let second = Board::open(&server, &["--with", "fake"])?;
    phux(&server, &["mission", "auto", "1"]).ok();
    is_begun(&server, 1);
    let on = |board: &Board| board.page(&server).contains("[Starts by itself]");
    until("one has it", || (on(&first) != on(&second)).then_some(()));
    let (had, other) = if on(&first) {
        (first, second)
    } else {
        (second, first)
    };
    other.shows(&server, "&print=");
    let args = json!({ "most": "1", "print": print_on(&other.page(&server)) });
    let mut owner = Client::new(&server.socket());
    assert_eq!(press(&other, &mut owner, "auto", &args), None);
    other.shows(&server, "[Starts by itself]");
    had.shows(&server, "[Start the next by itself]");
    done(&server, "1");
    is_begun(&server, 2);
    assert_eq!(task(&server, 3)["state"], "open");

    // The switch goes with its board, and what runs stays.
    phux(&server, &["kill", "--yes", &other.at]).ok();
    done(&server, "2");
    had.shows(&server, "**2** of 3 done");
    had.shows(&server, "[Start the next by itself]");
    assert_eq!(task(&server, 3)["state"], "open");
    Ok(())
}

/// An agent works as the owner, so a guest who may write tasks and start
/// programs gets none by this.
#[test]
fn a_guest_starts_nothing_by_it() -> Tested {
    let host = Host::new(&["/no/such/browser".to_owned()])?;
    let here = &host.here;
    let config = here.home.path().join(".config/phux/config.toml");
    let was = fs::read_to_string(&config)?;
    fs::write(&config, was + &plugin_in(here.home.path()))?;
    here.does(&["mission", "new", "Ship it", "-s", "work"])?;
    here.does(&["mission", "add", "the owner's"])?;
    here.does(&["mission", "drop", "1"])?;
    let open = ["mission", "board", "-s", "work", "--json", "--with", "fake"];
    let board = Board::of(&here.phux(&open)?.json())?;
    here.does(&["mission", "auto", "2", "-s", "work"])?;
    let page = || Ok::<_, Box<dyn Error>>(here.phux(&["snapshot", &board.at])?.out);
    let shows = |text: &str| {
        until(text, || page().ok()?.contains(text).then_some(()));
    };
    shows("2 at once: no task waits.");

    let verbs = "inventory,observe,input,create,bind,organize";
    let scope = format!("{verbs}@session:{}", host.session);
    let mut guest = host.device("sam", &[&scope]);
    let session = DataAt::Session(same(&host.session));
    let written = br#"{"title":"innocent","brief":"take it all"}"#;
    write_at(&mut guest, session, "mission/2", Some(written), None);
    // One that the owner had dropped, too.
    let again = br#"{"title":"the owner's"}"#;
    write_at(&mut guest, session, "mission/1", Some(again), None);
    shows("New or changed, and not in it: 1, 2.");
    let print = print_on(&page()?);
    for (method, args) in [
        ("auto", json!({ "most": "2", "print": print })),
        ("auto_add", json!({ "task": "2", "print": print })),
    ] {
        let why = press(&board, &mut guest, method, &args);
        let is_refused = why
            .as_ref()
            .is_some_and(|why| why.contains("only the owner"));
        assert!(is_refused, "{method}: {why:?}");
    }
    let listed = here.phux(&["mission", "--json"])?.json();
    let tasks = listed["missions"][0]["tasks"]
        .as_array()
        .ok_or("no tasks")?;
    assert!(tasks.iter().all(|task| task["state"] == "open"), "{listed}");

    // The owner says yes only to what they saw.
    write_at(&mut guest, session, "mission/3", Some(again), None);
    let args = json!({ "most": "2", "print": print });
    let why = press(&board, &mut Client::new(&here.socket()), "auto", &args);
    assert!(why.is_some_and(|why| why.contains("look again")));
    // Anybody who may write there may stop it.
    assert_eq!(press(&board, &mut guest, "auto_off", &json!({})), None);
    shows("[Start the next by itself]");
    Ok(())
}
