//! What a person had in phux 1.x is there when phux 2.0 starts for the first
//! time. The stores in `old-stores` were written by published releases:
//! `stable` by v0.192.1 and `blood` by 0.192.0+blood.f1ecd3e. Each server ran
//! in an empty home, was linked to a second computer, and had what the test
//! below finds. Its home is `@HOME@` there.

mod tried;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use phux_core::block::{BlockKey, RunState};
use phux_frozen::sqlite::Fixture;
use phux_protocol::v2::host::Reviewed;
use serde_json::{Value, json};

use crate::client::{Client, same};
use crate::goes_on::review;
use crate::life::state;
use crate::line::Computer;
use crate::server::{built, until};

mod compared;

type Tested = Result<(), Box<dyn Error>>;

const STABLE: [&str; 2] = [
    include_str!("old-stores/stable.sql"),
    include_str!("old-stores/stable-receipts.sql"),
];
const BLOOD: [&str; 2] = [
    include_str!("old-stores/blood.sql"),
    include_str!("old-stores/blood-receipts.sql"),
];

/// Where 1.x keeps its store.
fn folder(here: &Computer) -> PathBuf {
    here.home.path().join("state/phux-dev/org")
}

/// A computer where such a server ran.
fn left_by(parts: [&str; 2]) -> Result<Computer, Box<dyn Error>> {
    let here = Computer::new()?;
    let home = here.home.path();
    for dir in ["work/größe", "work/日本"] {
        fs::create_dir_all(home.join(dir))?;
    }
    fs::create_dir_all(folder(&here))?;
    let fixture = Fixture {
        name: String::new(),
        sql: parts
            .concat()
            .replace("@HOME@", home.to_str().ok_or("no text")?),
    };
    fixture.restore(&folder(&here).join("v1.sqlite3"))?;
    fs::write(folder(&here).join("v1.sqlite3.lock"), "")?;
    Ok(here)
}

/// Each file of 1.x, with its bytes and when it was written.
fn all_of_1x(here: &Computer) -> Result<BTreeMap<PathBuf, Vec<u8>>, Box<dyn Error>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder(here))? {
        let path = entry?.path();
        let mut bytes = fs::read(&path)?;
        bytes.extend(format!("{:?}", path.metadata()?.modified()?).bytes());
        found.insert(path, bytes);
    }
    Ok(found)
}

fn came(here: &Computer) -> Result<Value, Box<dyn Error>> {
    let mut asks = here.command(&["status", "--json"]);
    // On a slow disk a server that starts many shells answers late.
    let said = asks.env("PHUX_TIMEOUT", "90").output()?;
    assert!(said.status.success(), "{said:?}");
    Ok(serde_json::from_slice::<Value>(&said.stdout)?["came_along"].clone())
}

fn names(here: &Computer) -> Vec<String> {
    let mut client = Client::new(&here.socket());
    let view = client.host_view();
    let mut names: Vec<_> = view
        .sessions
        .iter()
        .map(|line| line.session.name.clone())
        .collect();
    names.sort();
    names
}

/// A client that watches this session, and its blocks in the order of its
/// tabs.
fn blocks(here: &Computer, name: &str) -> Result<(Client, Vec<BlockKey>), Box<dyn Error>> {
    let mut client = Client::new(&here.socket());
    let host = client.host_view();
    let named = host.sessions.iter().find(|line| line.session.name == name);
    let named = named.ok_or_else(|| format!("no {name}"))?;
    client.watch(same(&named.session.key));
    let view = client.mirror.view().ok_or("no view")?;
    let blocks = view.tabs().flat_map(|tab| tab.layout.blocks()).collect();
    Ok((client, blocks))
}

fn runs(client: &mut Client, block: BlockKey) {
    client.until("the shell begins", |client| {
        state(client, block) == Some(RunState::Running)
    });
}

fn note(client: &mut Client, block: BlockKey) -> Result<String, Box<dyn Error>> {
    let Reviewed { note, .. } = review(client, block)?;
    Ok(note.unwrap_or_default())
}

fn comes_along(parts: [&str; 2]) -> Tested {
    let here = left_by(parts)?;
    let before = all_of_1x(&here)?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    let expected = ["arbeit", "leer", "Ελλάδα", "עברית notes", "日本語"];
    let there = names(&here);
    assert!(
        expected
            .iter()
            .all(|name| there.contains(&(*name).to_owned())),
        "{there:?}"
    );
    assert_eq!(
        came(&here)?,
        json!({
            "sessions": 5, "tabs": 7, "panes": 9,
            "left": { "elsewhere": 2, "others": 1 },
            "why_nothing": null,
        })
    );

    // Shells begin where they were. A program waits: nobody knows whether it
    // may run twice.
    let (mut client, tiles) = blocks(&here, "arbeit")?;
    let [first, second, program] = tiles[..] else {
        return Err(format!("{tiles:?}").into());
    };
    runs(&mut client, first);
    runs(&mut client, second);
    let view = client.mirror.view().ok_or("no view")?;
    let tab = view.tabs().next().ok_or("no tab")?;
    assert_eq!(tab.name.as_deref(), Some("Übersicht ☃"));
    let at = here.phux(&["run", &format!("^{second}"), "pwd"])?;
    assert!(at.out.contains("/work/größe"), "{at:?}");
    assert_eq!(state(&client, program), None);
    assert!(review(&mut client, program)?.needs_owner);
    assert!(!here.home.path().join("work/ran").exists());

    // The splits too, and the agent among them.
    let (mut client, tiles) = blocks(&here, "日本語")?;
    let [_, left, agent, below] = tiles[..] else {
        return Err(format!("{tiles:?}").into());
    };
    runs(&mut client, left);
    runs(&mut client, below);
    assert_eq!(state(&client, agent), None);
    assert!(!note(&mut client, agent)?.contains("still runs"));
    assert_eq!(all_of_1x(&here)?, before, "1.x keeps what it has");

    // It happens once, whatever becomes of it here.
    for name in expected {
        here.does(&["kill", "--yes", name])?;
    }
    here.does(&["server", "restart"])?;
    let there = names(&here);
    assert!(!there.iter().any(|name| name == "日本語"), "{there:?}");

    // Unless a person asks for them.
    let again = ["server", "restore", "--from-1x", "--yes"];
    let running = here.phux(&again)?;
    assert!(running.err.contains("held by another"), "{running:?}");
    here.does(&["server", "stop", "--yes"])?;
    here.does(&again)?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    let (mut client, tiles) = blocks(&here, "日本語")?;
    runs(&mut client, tiles[1]);
    assert_eq!(state(&client, tiles[2]), None);
    assert_eq!(all_of_1x(&here)?, before);
    Ok(())
}

#[test]
fn what_the_stable_1x_had_comes_along() -> Tested {
    comes_along(STABLE)
}

#[test]
fn what_the_1x_of_blood_had_comes_along() -> Tested {
    comes_along(BLOOD)
}

/// A session that is asked for at the start is for a person who has none.
#[test]
fn a_first_start_with_a_session_begins_with_those_of_1x() -> Tested {
    let here = left_by(STABLE)?;
    let mut server = here.command(&["server", "--session", "work"]).spawn()?;
    until("the server", || {
        (here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
    });
    let there = names(&here);
    here.does(&["server", "stop", "--yes"])?;
    server.wait()?;
    assert!(there.contains(&"arbeit".to_owned()), "{there:?}");
    assert!(!there.contains(&"work".to_owned()), "{there:?}");
    Ok(())
}

#[test]
fn only_the_usual_server_takes_it_over() -> Tested {
    let here = left_by(STABLE)?;
    let other = here.home.path().join("other/phux2.sock");
    let other = other.to_str().ok_or("no text")?;
    here.does(&["--socket", other, "server", "--ensure", "--no-seed"])?;
    let status = here.phux(&["--socket", other, "status", "--json"])?.json();
    let listed = here.phux(&["--socket", other, "ls", "--json"])?;
    here.does(&["--socket", other, "server", "stop", "--yes"])?;
    assert!(status["came_along"].is_null(), "{status}");
    assert!(!listed.out.contains("arbeit"), "{listed:?}");
    Ok(())
}

/// It starts all the same, and says why nothing came.
#[test]
fn a_store_that_can_not_be_read_keeps_nobody_from_starting() -> Tested {
    let whole = |here: &Computer| fs::read(folder(here).join("v1.sqlite3"));
    let foreign = "CREATE TABLE songs (name TEXT);";
    let newer = STABLE[0].replacen("user_version = 1", "user_version = 99", 1);
    let cut = |here: &Computer| -> Tested {
        let mut bytes = whole(here)?;
        bytes.truncate(bytes.len() / 2);
        Ok(fs::write(folder(here).join("v1.sqlite3"), bytes)?)
    };
    for (what, parts, breaks) in [
        ("cut", STABLE, true),
        ("foreign", [foreign, ""], false),
        ("newer", [&newer, STABLE[1]], false),
    ] {
        let here = left_by(parts)?;
        if breaks {
            cut(&here)?;
        }
        let before = all_of_1x(&here)?;
        here.does(&["server", "--ensure"])?;
        let came = came(&here)?;
        assert!(came["why_nothing"].is_string(), "{what}: {came}");
        assert_eq!(came["sessions"], 0, "{what}");
        assert_eq!(here.blocks()?.len(), 1, "{what}: a shell to begin with");
        assert_eq!(all_of_1x(&here)?, before, "{what}");
    }
    Ok(())
}

/// Who began 2.0 beside a 1.x server and went on in both hears after the update
/// what only the old one has. What it says to type opens as much in the new
/// one, also from a pane of the old one, and nothing there is lost.
#[test]
fn what_was_made_in_the_old_server_since_is_named() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let my_work = here.home.path().join("my work");
    fs::create_dir(&my_work)?;
    // As the shell there names it: a Mac's temporary folder is behind a link.
    let my_work = my_work.canonicalize()?;
    let my_work = my_work.to_str().ok_or("no text")?;
    let in_old = |args: &[&str]| here.does(&[&["--socket", old], args].concat());
    here.starts_1x()?;
    in_old(&["new", "--json", "-s", "both"])?;
    in_old(&["new", "--json", "-s", "closed"])?;

    here.does(&["server", "--ensure"])?;
    here.does(&["new", "--json", "-s", "only here"])?;
    here.does(&["kill", "--yes", "closed"])?;
    in_old(&["new", "--json", "-s", "later", "-c", my_work])?;
    in_old(&["spawn", "--session", "both", "-c", my_work])?;

    let two = format!("  phux --socket {}", here.socket().display());
    // It is said without them when a busy machine is slow to read the old store.
    let said = until("what only the old one has", || {
        let said = here.phux(&["update", "--after"]).ok()?.out;
        said.contains(&two).then_some(said)
    });
    let opens: Vec<_> = said.lines().filter(|line| line.starts_with(&two)).collect();
    let folder = format!("-c '{my_work}'");
    let expected = [
        format!("{two} spawn --session 'both' {folder}"),
        format!("{two} new --json -s 'later' {folder}"),
    ];
    assert_eq!(opens, expected, "{said}");
    let phux = built("phux").into_string().map_err(|_| "no text")?;
    for line in opens {
        in_old(&["run", "later", &line.trim().replacen("phux", &phux, 1)])?;
    }
    let there = names(&here);
    for name in ["both", "later", "only here"] {
        assert!(there.contains(&name.to_owned()), "{there:?}");
    }
    assert!(!there.contains(&"closed".to_owned()), "{there:?}");
    assert_eq!(blocks(&here, "both")?.1.len(), 2);
    Ok(())
}

/// Nothing runs twice, and the tile says where it runs until it does not.
#[test]
fn what_still_runs_in_the_old_server_waits() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let work = here.home.path().join("work");
    fs::create_dir(&work)?;
    let in_old = |args: &[&str]| here.does(&[&["--socket", old], args].concat());
    here.starts_1x()?;
    in_old(&["new", "--json", "-s", "shell"])?;
    let went = format!("cd {}; touch there", work.display());
    in_old(&["send-keys", "shell", &went, "Enter"])?;
    until("it went there", || {
        work.join("there").exists().then_some(())
    });
    let program = "echo ran >> ran; exec sleep 600";
    let program = ["--", "/bin/sh", "-c", program];
    in_old(&[&["new", "--json", "-s", "program"], &program[..]].concat())?;
    let ran = here.home.path().join("ran");
    until("it runs", || ran.exists().then_some(()));

    here.does(&["server", "--ensure"])?;
    let (mut client, tiles) = blocks(&here, "shell")?;
    runs(&mut client, tiles[0]);
    let at = here.phux(&["run", "shell", "pwd"])?;
    assert!(at.out.contains("/work"), "where it is now: {at:?}");
    let (mut client, tiles) = blocks(&here, "program")?;
    assert!(note(&mut client, tiles[0])?.contains("still runs in the old phux server"));
    until("the tile says so", || {
        let shown = here.phux(&["snapshot", "--rendered", "program"]);
        let shown = shown.ok()?.out;
        let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        shown
            .contains("was not started yet. It still runs in the old phux server")
            .then_some(())
    });
    assert!(
        here.phux(&["ls"])?
            .err
            .contains("tabs and folders came along")
    );

    in_old(&["server", "stop", "--yes"])?;
    client.until("the words go", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(tiles[0]));
        let status = live.and_then(|live| live.status.as_ref());
        status.is_some_and(|status| status.note.is_none())
    });
    assert_eq!(fs::read_to_string(&ran)?, "ran\n", "once");
    Ok(())
}
