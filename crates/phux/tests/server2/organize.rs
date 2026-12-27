//! Tabs sorted into sessions by the repository of their folders, and back.

use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{PlaceAt, TabKey};
use serde_json::{Value, json};

use crate::cli::{phux, shows, with};
use crate::client::Client;
use crate::creators::{announce, block_id, list_done, register};
use crate::door::Door;
use crate::life::session;
use crate::server::Server;

type Tested = Result<(), Box<dyn Error>>;

/// A folder below a new repository with this name.
fn repository(server: &Server, name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let root = server.home.path().join("src").join(name);
    std::fs::create_dir_all(root.join(".git"))?;
    std::fs::create_dir(root.join("deep"))?;
    let config = format!("[remote \"origin\"]\n\turl = https://example.org/us/{name}.git\n");
    std::fs::write(root.join(".git/config"), config)?;
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n")?;
    Ok(root.join("deep"))
}

/// One more program in session `work`, in a tab of its own.
fn runs_in(server: &Server, folder: &Path) -> Result<String, Box<dyn Error>> {
    runs_at(server, ["--session", "work"], folder)
}

fn runs_at(server: &Server, at: [&str; 2], folder: &Path) -> Result<String, Box<dyn Error>> {
    let folder = folder.to_str().ok_or("no text")?;
    let args = [&["spawn"], &at[..], &["--cwd", folder, "--", "cat"]].concat();
    let made = phux(server, &args);
    made.ok();
    Ok(made.out.trim().to_owned())
}

/// Every session with its tabs, their names and how they are divided.
fn all(server: &Server) -> Result<Vec<Value>, Box<dyn Error>> {
    let mut all = Vec::new();
    for line in Client::new(&server.socket()).host_view().sessions {
        let mut client = Client::new(&server.socket());
        client.watch(SessionKey::from_bytes(*line.session.key.as_bytes()));
        let view = client.session_view();
        let tabs: Vec<_> = serde_json::to_value(&view.tabs)?
            .as_array()
            .ok_or("no tabs")?
            .iter()
            .map(|tab| json!([tab["key"], tab["name"], tab["layout"]]))
            .collect();
        all.push(json!([
            view.session.key,
            view.session.name,
            view.session.tabs,
            tabs
        ]));
    }
    all.sort_by_key(ToString::to_string);
    Ok(all)
}

fn name_the_tab_of(server: &Server, at: &str, name: &str) -> Tested {
    let listed = phux(server, &["ls", "--json"]).json();
    let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
    let block = blocks.iter().find(|block| block["at"] == at);
    let tab: TabKey = serde_json::from_value(block.ok_or("no block")?["place"]["tab"].clone())?;
    let request = Request::rename_tab(tab, Some(name.to_owned()));
    let mut client = Client::new(&server.socket());
    client.done(&request);
    Ok(())
}

/// In which session each block is.
fn homes(server: &Server) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let listed = phux(server, &["ls", "--json"]).json();
    let sessions = listed["sessions"].as_array().ok_or("no sessions")?;
    let blocks = listed["blocks"].as_array().ok_or("no blocks")?.iter();
    let mut homes: Vec<_> = blocks
        .map(|block| {
            assert_eq!(block["state"], "running", "{block}");
            let home = sessions.iter().find(|one| one["key"] == block["session"]);
            let name = home.and_then(|home| home["name"].as_str());
            let at = block["at"].as_str().unwrap_or_default();
            (at.to_owned(), name.unwrap_or_default().to_owned())
        })
        .collect();
    homes.sort();
    Ok(homes)
}

/// The tab with this name, as it is divided, and the session it is in.
fn tab_of(server: &Server, name: &str) -> Result<(Value, Value), Box<dyn Error>> {
    for session in all(server)? {
        let mut tabs = session[3].as_array().ok_or("no tabs")?.iter();
        if let Some(tab) = tabs.find(|tab| tab[1] == name) {
            return Ok((tab[2].clone(), session[1].clone()));
        }
    }
    Err(format!("no tab {name}").into())
}

#[test]
fn tabs_go_whole_to_the_session_of_their_repository_and_back() -> Tested {
    let mut server = Server::new();
    let (one, two) = (repository(&server, "one")?, repository(&server, "two")?);
    // The first of them is in the home, which is in no repository.
    let plain = with(&server, "work", &["cat"]);
    let whole = runs_in(&server, &one)?;
    let beside = runs_at(&server, ["--target", &whole], &one)?;
    name_the_tab_of(&server, &whole, "whole")?;
    let mixed = runs_in(&server, &one)?;
    let below = runs_at(&server, ["--target", &mixed], &two)?;
    let last = runs_at(&server, ["--target", &below], &two)?;
    name_the_tab_of(&server, &mixed, "mixed")?;
    let even = runs_in(&server, &one)?;
    let other = runs_at(&server, ["--target", &even], &two)?;
    let before = all(&server)?;
    let divided = [tab_of(&server, "whole")?.0, tab_of(&server, "mixed")?.0];

    let dry = phux(&server, &["organize", "--dry-run", "--json"]).json();
    let sorted = |blocks: &Value| {
        let blocks = blocks.as_array().into_iter().flatten();
        blocks
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    };
    let set = |blocks: &[&String]| {
        blocks
            .iter()
            .map(|at| (*at).clone())
            .collect::<BTreeSet<_>>()
    };
    let moves = dry["moves"].as_array().ok_or("no moves")?;
    let moves: Vec<_> = moves
        .iter()
        .map(|one| {
            (
                sorted(&one["blocks"]),
                one["to"].as_str(),
                one["belong"].as_u64(),
            )
        })
        .collect();
    let wanted = [
        (set(&[&whole, &beside]), Some("one"), Some(2)),
        (set(&[&mixed, &below, &last]), Some("two"), Some(2)),
    ];
    assert_eq!(moves, wanted, "{dry}");
    let stays = dry["stays"].as_array().ok_or("no stays")?;
    let stays: Vec<_> = stays.iter().map(|one| sorted(&one["blocks"])).collect();
    assert_eq!(stays, [set(&[&plain]), set(&[&even, &other])], "{dry}");
    let said = phux(&server, &["organize", "--dry-run"]);
    said.ok();
    for words in [
        "is in no repository",
        "all of the tab is in",
        "2 of the 3 in the tab are in",
        "a tab stays whole",
    ] {
        assert!(said.out.contains(words), "{words}: {said:?}");
    }
    assert_eq!(all(&server)?, before, "a dry run changes nothing");

    let types = ["send-keys", &below, "the same program", "Enter"];
    phux(&server, &types).ok();
    phux(&server, &["organize"]).ok();
    shows(&server, &below, "the same program");
    let [as_it_was, mixed_as_it_was] = divided;
    assert_eq!(tab_of(&server, "whole")?, (as_it_was, "one".into()));
    assert_eq!(tab_of(&server, "mixed")?, (mixed_as_it_was, "two".into()));
    let stay = homes(&server)?
        .into_iter()
        .filter(|(_, home)| home == "work");
    let stay: BTreeSet<_> = stay.map(|(at, _)| at).collect();
    assert_eq!(stay, set(&[&plain, &even, &other]));

    // The server still knows the run when it was started again.
    server.restart();
    let undo = phux(&server, &["organize", "--undo"]);
    undo.ok();
    assert_eq!(all(&server)?, before, "{undo:?}");
    let again = phux(&server, &["organize", "--undo", "--json"]);
    assert_eq!(again.refusal().0, "no_such_target");
    Ok(())
}

/// A program of its own has a block that is in no folder.
#[test]
fn a_block_without_a_folder_stays_where_it_is() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let room = block_id(&door.until_type("block_announced")).parse()?;
    door.send_line(&list_done(&ready));
    let at = PlaceAt::NewTab {
        session: work,
        index: None,
        name: None,
    };
    client.done(&Request::place(room, at));
    let before = all(&server)?;
    let said = phux(&server, &["organize"]);
    said.ok();
    assert!(said.out.contains("it has no folder"), "{said:?}");
    assert!(said.out.contains("Nothing to move"), "{said:?}");
    assert_eq!(all(&server)?, before);
    Ok(())
}

/// A session can't have the name of this repository, so nothing is done.
#[test]
fn a_run_that_does_nothing_leaves_the_one_before_to_be_undone() -> Tested {
    let server = Server::new();
    let folder = repository(&server, "one")?;
    with(&server, "work", &["cat"]);
    let moved = runs_in(&server, &folder)?;
    phux(&server, &["organize"]).ok();
    runs_in(&server, &repository(&server, "a:b")?)?;
    let refused = phux(&server, &["organize"]);
    assert_eq!(refused.code, Some(1), "{refused:?}");
    phux(&server, &["organize", "--undo"]).ok();
    assert!(homes(&server)?.contains(&(moved, "work".to_owned())));
    Ok(())
}

#[test]
fn a_second_run_has_nothing_to_do() -> Tested {
    let server = Server::new();
    let folders = [repository(&server, "one")?, repository(&server, "two")?];
    with(&server, "work", &["cat"]);
    for folder in &folders {
        runs_in(&server, folder)?;
    }
    phux(&server, &["organize"]).ok();
    let once = all(&server)?;
    let said = phux(&server, &["organize"]);
    said.ok();
    assert!(said.out.contains("Nothing to move"), "{said:?}");
    assert_eq!(all(&server)?, once);
    // And the run before it can still be taken back.
    phux(&server, &["organize", "--undo"]).ok();
    assert!(homes(&server)?.iter().all(|(_, home)| home == "work"));
    Ok(())
}

/// What a person changed since stays, and the rest goes back.
#[test]
fn an_undo_says_what_it_leaves() -> Tested {
    let server = Server::new();
    let folder = repository(&server, "one")?;
    with(&server, "work", &["cat"]);
    let (first, second) = (runs_in(&server, &folder)?, runs_in(&server, &folder)?);
    phux(&server, &["organize", "work"]).ok();
    with(&server, "other", &["cat"]);
    phux(&server, &["mv", &first, "other"]).ok();
    let undo = phux(&server, &["organize", "--undo"]);
    assert_eq!(undo.code, Some(1), "{undo:?}");
    let homes = homes(&server)?;
    assert!(homes.contains(&(first, "other".to_owned())), "{homes:?}");
    assert!(homes.contains(&(second, "work".to_owned())), "{homes:?}");
    let none = phux(&server, &["organize", "--json", "nowhere"]);
    assert_eq!(none.refusal().0, "no_such_target");
    Ok(())
}
