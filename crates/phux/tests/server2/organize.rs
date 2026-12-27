//! Blocks sorted into sessions by the repository of their folder, and back.

use std::error::Error;
use std::path::{Path, PathBuf};

use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::TabKey;
use serde_json::{Value, json};

use crate::cli::{phux, shows, with};
use crate::client::Client;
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

/// Name it `both`.
fn name_the_tab_of(server: &Server, at: &str) -> Tested {
    let listed = phux(server, &["ls", "--json"]).json();
    let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
    let block = blocks.iter().find(|block| block["at"] == at);
    let tab: TabKey = serde_json::from_value(block.ok_or("no block")?["place"]["tab"].clone())?;
    let request = Request::rename_tab(tab, Some("both".to_owned()));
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

#[test]
fn blocks_go_to_the_session_of_their_repository_and_back() -> Tested {
    let server = Server::new();
    let (one, two) = (repository(&server, "one")?, repository(&server, "two")?);
    // The first of them is in the home, which is in no repository.
    let plain = with(&server, "work", &["cat"]);
    let in_one = runs_in(&server, &one)?;
    let in_two = runs_at(&server, ["--target", &in_one], &two)?;
    let also_two = runs_in(&server, &two)?;
    name_the_tab_of(&server, &in_one)?;
    let before = all(&server)?;

    let dry = phux(&server, &["organize", "--dry-run", "--json"]).json();
    let moves: Vec<_> = [(&in_one, "one"), (&in_two, "two"), (&also_two, "two")]
        .map(|(at, to)| json!({ "block": at, "from": "work", "to": to }))
        .into();
    assert_eq!(dry["moves"], json!(moves), "{dry}");
    assert_eq!(dry["stays"][0]["block"], plain, "{dry}");
    let said = phux(&server, &["organize", "--dry-run"]);
    said.ok();
    assert!(said.out.contains("is in no repository"), "{said:?}");
    assert_eq!(all(&server)?, before, "a dry run changes nothing");

    phux(
        &server,
        &["send-keys", &in_two, "the same program", "Enter"],
    )
    .ok();
    phux(&server, &["organize"]).ok();
    shows(&server, &in_two, "the same program");
    let sorted = homes(&server)?;
    let home = |at: &str, name: &str| (at.to_owned(), name.to_owned());
    let mut wanted = vec![
        home(&plain, "work"),
        home(&in_one, "one"),
        home(&in_two, "two"),
        home(&also_two, "two"),
    ];
    wanted.sort();
    assert_eq!(sorted, wanted);

    let undo = phux(&server, &["organize", "--undo"]);
    undo.ok();
    assert_eq!(all(&server)?, before, "{undo:?}");
    let again = phux(&server, &["organize", "--undo", "--json"]);
    assert_eq!(again.refusal().0, "no_such_target");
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
