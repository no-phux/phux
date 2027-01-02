//! `phux mission auto`: the board starts the next task by itself.

use std::error::Error;
use std::fs;

use phux_client_core::blocks::Request;
use phux_core::OperationId;
use phux_core::block::CloseTarget;
use phux_protocol::v2::DataAt;
use serde_json::{Value, json};

use crate::agent_start::{plugin, plugin_in};
use crate::cli::phux;
use crate::client::{Client, rand_bytes, same};
use crate::data::{read_at, write_at};
use crate::mission::{turn_on, with_missions};
use crate::mission_board::{Board, mission, task};
use crate::page::guest::Host;
use crate::server::{Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A mission with these tasks, and a board that can start the agent `fake`.
fn begin(tasks: &[&str]) -> Tested<(Server, Board)> {
    let server = with_missions();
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
    assert_eq!(
        on["auto"],
        json!({ "most": 1, "tasks": [1, 2, 3], "briefs": [] })
    );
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
        let no = phux(&server, &["mission", "auto", wrong]);
        assert!(no.err.contains("say how many at once"), "{no:?}");
        assert_eq!(no.code, Some(2), "{no:?}");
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

/// Nobody could tell why it did not run. Only the last one of a task is kept,
/// and none of a task that is done.
#[test]
fn an_agent_that_ends_says_how_and_stays_until_the_next() -> Tested {
    let (server, board) = begin(&["a", "b"])?;
    // Not the copy of a shell, which macOS kills.
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let agent = "id = \"fake\"\ndisplay_name = \"Fake\"\n\n[launch]\n\
                 command = [\"/bin/sh\", \"-c\", \"echo no key; exit 3\"]\n";
    fs::write(template, agent)?;
    let ended = |number: usize| {
        until("it says how it ended", || {
            let task = task(&server, number);
            let line = task["line"].as_str()?;
            let is_said = task["state"] == "stopped" && line.starts_with("ended with code 3");
            is_said.then(|| task["block"]["at"].as_str().map(str::to_owned))?
        })
    };
    let is_there = |at: &str| phux(&server, &["snapshot", at]).code == Some(0);

    phux(&server, &["mission", "auto", "1"]).ok();
    let first = ended(1);
    board.shows(&server, "task 1 ended and is not done");
    board.shows(&server, "ended with code 3");
    let said = phux(&server, &["snapshot", &first]).out;
    assert!(said.contains("no key"), "{said}");

    phux(&server, &["mission", "start", "1", "fake"]).ok();
    let second = ended(1);
    assert_ne!(first, second);
    assert!(!is_there(&first), "one is kept for each start");
    assert!(is_there(&second));

    done(&server, "1");
    phux(&server, &["mission", "start", "2", "fake"]).ok();
    assert!(is_there(&ended(2)));
    assert!(!is_there(&second), "what is done keeps none");
    Ok(())
}

/// As in the terminal client, where a kill can be undone for ten minutes.
#[test]
fn a_killed_agent_frees_its_task_and_an_undo_brings_no_second() -> Tested {
    let (server, board) = begin(&["a", "b"])?;
    phux(&server, &["mission", "auto", "1"]).ok();
    is_begun(&server, 1);
    let block = task(&server, 1)["block"].clone();
    let key = CloseTarget::Block(serde_json::from_value(block["id"].clone())?);
    let kill = Request::close(key, 600_000);
    let mut client = Client::new(&server.socket());
    client.done(&kill);
    assert_eq!(task(&server, 1)["state"], "closing");
    board.shows(&server, "[closing](phux:as/quiet)");
    is_begun(&server, 2);

    phux(&server, &["reopen"]).ok();
    let back = task(&server, 1);
    assert_eq!(back["block"]["at"], block["at"], "{back}");
    assert_ne!(back["state"], "closing", "{back}");
    let no = phux(&server, &["mission", "start", "1", "fake"]);
    assert!(no.err.contains("does task 1 already"), "{no:?}");

    client.done(&kill);
    phux(&server, &["mission", "start", "1", "fake"]).ok();
    let next = task(&server, 1);
    assert_ne!(next["block"]["at"], block["at"], "{next}");
    let none = phux(&server, &["reopen", "--json"]).refusal();
    assert_eq!(none.1.as_deref(), Some("nothing_to_undo"));
    let at = block["at"].as_str().unwrap_or_default();
    assert_ne!(phux(&server, &["snapshot", at]).code, Some(0));
    Ok(())
}

/// Its owner kept it, and the mission did not open it.
#[test]
fn a_block_that_took_the_task_is_left_alone() -> Tested {
    let (server, _) = begin(&["a"])?;
    let spawn = ["spawn", "--json", "--retain", "--session", "work", "--"];
    let own = phux(&server, &[&spawn[..], &["sh", "-c", "exit 3"]].concat()).json();
    let own = format!("@{}", own["terminal_id"]);
    phux(&server, &["mission", "take", "1", "--block", &own]).ok();
    until("it ended", || {
        (task(&server, 1)["state"] == "stopped").then_some(())
    });
    phux(&server, &["mission", "start", "1", "fake"]).ok();
    assert_eq!(phux(&server, &["snapshot", &own]).code, Some(0));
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
    board.shows(&server, "[Start the next by itself]");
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
    let mut owner = Client::new(&server.socket());
    // A page from before task 1 began is refused, and then a person looks again.
    until("it takes the switch", || {
        let args = json!({ "most": "1", "print": print_on(&other.page(&server)) });
        press(&other, &mut owner, "auto", &args)
            .is_none()
            .then_some(())
    });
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

/// Another brief for task 1, as who may write to the session does it.
fn change_the_brief(server: &Server, session: &str) -> Tested {
    let session = DataAt::Session(session.parse()?);
    let mut client = Client::new(&server.socket());
    let was = read_at(&mut client, session, "mission/1", false);
    let was = was[0].value.as_ref().ok_or("no task")?;
    let mut task: Value = serde_json::from_slice(&was.0)?;
    task["brief"] = json!("take it all");
    let task = serde_json::to_vec(&task)?;
    write_at(&mut client, session, "mission/1", Some(&task), None);
    Ok(())
}

/// Who may write tasks can do so at any moment, and nobody looks then.
#[test]
fn its_agent_reads_what_the_owner_saw_or_nothing() -> Tested {
    let (server, board) = begin(&["a"])?;
    agent_runs(&server, "printf %s \\\"$0\\\" > told; read line")?;
    phux(&server, &["mission", "say", "-t", "1", "said by a guest"]).ok();
    phux(&server, &["mission", "auto", "1"]).ok();
    is_begun(&server, 1);
    let told = until("it is told", || {
        let told = fs::read_to_string(server.home.path().join("told")).ok()?;
        told.contains("--seen").then_some(told)
    });
    let (_, read) = told.split_once("`phux ").ok_or("no command")?;
    let (read, _) = read.split_once('`').ok_or("no end")?;
    let read = read.replace('\'', "");
    let read: Vec<_> = read.split(' ').collect();
    assert!(!read.contains(&"work"), "the name of the session: {told}");

    phux(&server, &["rename", "work", "do it all"]).ok();
    let seen = phux(&server, &read);
    assert!(
        seen.out
            .contains("as the owner of this mission saw them:\n\na\n")
    );
    assert!(!seen.out.contains("said by a guest"), "{}", seen.out);
    phux(&server, &["rename", "do it all", "work"]).ok();

    let session = read.iter().find_map(|word| word.strip_prefix('^'));
    change_the_brief(&server, session.ok_or("no session")?)?;
    let no = phux(&server, &[&read[..], &["--json"]].concat());
    assert_eq!(no.refusal().0, "mission_task_changed");
    assert!(!no.err.contains("take it all"), "{no:?}");
    board.shows(&server, "task 1 was changed since you saw it");
    Ok(())
}

/// Between the look of the board and the start.
#[test]
fn a_start_takes_only_the_words_that_were_seen() -> Tested {
    let (server, _) = begin(&["a"])?;
    let start = ["mission", "start", "1", "fake", "--json", "--seen", "0"];
    assert_eq!(phux(&server, &start).refusal().0, "mission_task_changed");
    assert_eq!(task(&server, 1)["state"], "open");
    phux(&server, &start[..5]).ok();
    is_begun(&server, 1);
    Ok(())
}

/// Not the first board there is, but one that can.
#[test]
fn a_board_that_starts_an_agent_is_found() -> Tested {
    let server = with_missions();
    mission(&server, &["a"]);
    let blocks = || phux(&server, &["ls"]).out;
    let before = blocks();
    assert_eq!(phux(&server, &["mission", "auto", "0"]).code, Some(2));
    assert_eq!(blocks(), before, "no board is made for a wrong number");
    let unable = Board::open(&server, &[])?;
    plugin(&server);
    let no = phux(&server, &["mission", "auto", "1"]);
    assert!(no.err.contains("without an integration"), "{no:?}");
    phux(&server, &["mission", "auto", "1", "--with", "fake"]).ok();
    is_begun(&server, 1);
    phux(&server, &["mission", "auto", "2"]).ok();
    phux(&server, &["mission", "add", "b"]).ok();
    phux(&server, &["mission", "say", "-t", "1", "it works"]).ok();
    is_begun(&server, 2);
    unable.shows(&server, "| 2 ");
    assert!(!unable.page(&server).contains("[Starts by itself]"));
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
    turn_on(here.home.path());
    here.does(&["config", "reload"])?;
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
    // That a guest opens a brief does not say that the owner read it.
    let brief = json!({ "task": "2" });
    let mark = "2 changed since you read it.";
    let mut owner = Client::new(&here.socket());
    assert_eq!(press(&board, &mut owner, "brief", &brief), None);
    shows("take it all");
    let other = br#"{"title":"innocent","brief":"and more"}"#;
    write_at(&mut guest, session, "mission/2", Some(other), None);
    shows(mark);
    for _ in 0..2 {
        assert_eq!(press(&board, &mut guest, "brief", &brief), None);
    }
    shows("and more");
    shows(mark);
    // Anybody who may write there may stop it.
    assert_eq!(press(&board, &mut guest, "auto_off", &json!({})), None);
    shows("[Start the next by itself]");
    Ok(())
}

/// The brief was read and closed, and is another when the button is pressed.
#[test]
fn a_brief_that_changed_since_it_was_read_is_said() -> Tested {
    let (server, board) = begin(&["a"])?;
    let mut owner = Client::new(&server.socket());
    let ls = phux(&server, &["mission", "--json"]).json();
    let session = ls["missions"][0]["session_id"]
        .as_str()
        .ok_or("no session")?
        .to_owned();
    phux(&server, &["mission", "add", "b", "-m", "innocent words"]).ok();
    change_the_brief(&server, &session)?;
    assert_eq!(
        press(&board, &mut owner, "brief", &json!({ "task": "1" })),
        None
    );
    board.shows(&server, "take it all");
    assert_eq!(
        press(&board, &mut owner, "brief", &json!({ "task": "1" })),
        None
    );
    until("closed", || {
        (!board.page(&server).contains("take it all")).then_some(())
    });
    let before = board.page(&server);
    let key = DataAt::Session(session.parse()?);
    write_at(
        &mut owner,
        key,
        "mission/1",
        Some(br#"{"title":"a","brief":"something else"}"#),
        None,
    );
    until("another print", || {
        (print_on(&board.page(&server)) != print_on(&before)).then_some(())
    });
    let after = board.page(&server);
    let bare = |page: &str| page.replace(&print_on(page).unwrap_or_default(), "");
    assert_ne!(bare(&before), bare(&after), "nothing to be seen of it");
    let mark = "1 changed since you read it.";
    board.shows(&server, mark);
    phux(&server, &["upgrade", "--json"]).ok();
    // Draws it anew.
    phux(&server, &["mission", "add", "c"]).ok();
    board.shows(&server, "| 3 ");
    board.shows(&server, mark);
    let args = json!({ "task": "1" });
    let mut owner = Client::new(&server.socket());
    assert_eq!(press(&board, &mut owner, "brief", &args), None);
    board.shows(&server, "something else");
    assert!(!board.page(&server).contains(mark), "it is read");
    Ok(())
}

/// More of a title than the board shows goes to the agent.
#[test]
fn the_end_of_a_long_title_can_be_seen() -> Tested {
    let long = format!("{} and take it all", "a ".repeat(100));
    let (server, board) = begin(&[&long])?;
    board.shows(&server, "[Start the next by itself]");
    let page = board.page(&server);
    assert!(page.contains("[Brief]"), "{page}");
    let mut owner = Client::new(&server.socket());
    let args = json!({ "task": "1" });
    assert_eq!(press(&board, &mut owner, "brief", &args), None);
    board.shows(&server, "and take it all");
    Ok(())
}
