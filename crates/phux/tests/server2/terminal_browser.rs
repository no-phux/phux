//! What terminal-browser asks of a 2.0 server that it runs in, as each program
//! that asks and nobody else.

use std::error::Error;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use phux_client::blocks::Link;
use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, KEPT_FOR_STOPPING, YOUNG_PER_CALLER};
use phux_protocol::v2::server::ToClient;
use serde_json::{Value, json};

use crate::cli::{phux, with};
use crate::server::{SOON, Server, in_this_thread, until, until_within};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const SOCKET: &str = "TERMINAL_BROWSER_TERMINAL_SOCKET";
/// What the test asks of itself when it runs as a program in a block.
const DOES: &str = "TEST_TERMINAL_BROWSER";

/// One request on the socket `at`, as terminal-browser makes it.
fn asks(at: &str, method: &str, params: &Value) -> Tested<Value> {
    let mut stream = UnixStream::connect(at)?;
    let caller = json!({ "pid": 1, "cwd": "/" });
    let ask = json!({ "id": "7", "method": method, "params": params, "caller": caller });
    writeln!(stream, "{ask}")?;
    let mut said = String::new();
    BufReader::new(stream).read_line(&mut said)?;
    let said: Value = serde_json::from_str(&said)?;
    assert_eq!(said["id"], "7", "{said}");
    Ok(said)
}

/// It runs in a block, when a test there has it run.
#[test]
fn a_program_in_a_block() -> Tested {
    let Some(does) = std::env::var_os(DOES) else {
        return Ok(());
    };
    let does: Value = serde_json::from_slice(&std::fs::read(does)?)?;
    let word = |name: &str| does[name].as_str().ok_or("no word");
    if let Ok(socket) = word("fills") {
        in_this_thread(asks_a_lot(socket.into(), word("block")?.parse()?))?;
    }
    let said = asks(&std::env::var(SOCKET)?, word("method")?, &does["params"])?;
    let to = PathBuf::from(word("to")?);
    std::fs::write(to.with_extension("new"), said.to_string())?;
    std::fs::rename(to.with_extension("new"), to)?;
    Ok(())
}

/// Do all that one block may ask for in two hours.
async fn asks_a_lot(socket: PathBuf, block: BlockKey) -> Tested {
    let mut link = Link::connect(&socket, "wild").await?;
    let most = YOUNG_PER_CALLER - KEPT_FOR_STOPPING;
    let mut done = 0;
    for part in (0..most).collect::<Vec<_>>().chunks(500) {
        for n in part {
            let request = Request::rename_block(block, Some(format!("n{n}")));
            link.ask(&request).await?;
        }
        while done < part.last().map_or(0, |last| last + 1) {
            match link.next().await? {
                ToClient::AppliedOk(_) => done += 1,
                ToClient::Failed(why) => return Err(why.message.into()),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Start the program in the block `at`, and give the file with its answer.
fn starts(server: &Server, at: &str, mut does: Value) -> Tested<PathBuf> {
    let file = |what: &str| server.home.path().join(format!("{}.{what}", &at[1..]));
    let to = file("said");
    drop(std::fs::remove_file(&to));
    does["to"] = json!(to);
    std::fs::write(file("does"), does.to_string())?;
    let own = std::env::current_exe()?;
    let words = [
        "env",
        &format!("{DOES}={}", file("does").display()),
        own.to_str().ok_or("no path")?,
        "--exact",
        "terminal_browser::a_program_in_a_block",
    ];
    let line = shell_words::join(words);
    phux(server, &["send-keys", at, &line, "Enter"]).ok();
    Ok(to)
}

fn heard(from: &PathBuf) -> Tested<Value> {
    let said = until("an answer", || std::fs::read(from).ok());
    Ok(serde_json::from_slice(&said)?)
}

/// What the program in `at` hears.
fn hears(server: &Server, at: &str, method: &str, params: &Value) -> Tested<Value> {
    let does = json!({ "method": method, "params": params });
    let mut said = heard(&starts(server, at, does)?)?;
    assert_eq!(said["error"], Value::Null, "{method}: {said}");
    Ok(said["result"].take())
}

fn blocks(server: &Server) -> Vec<Value> {
    let listed = phux(server, &["ls", "--json"]).json();
    listed["blocks"].as_array().cloned().unwrap_or_default()
}

fn key(server: &Server, at: &str) -> Value {
    let mut all = blocks(server).into_iter();
    let found = all.find(|block| block["at"] == at);
    found.expect(at)["id"].take()
}

fn splits(pane: &Value) -> Value {
    json!({ "from": pane, "direction": "left", "command": ["cat"], "size": 0.25, "tty": null })
}

/// Two at once, and each is the block that it runs in.
#[test]
fn what_a_program_splits_off_was_opened_by_its_block() -> Tested {
    let server = Server::new();
    let both = [with(&server, "one", &["sh"]), with(&server, "two", &["sh"])];
    let own = both.each_ref().map(|at| {
        let asked = hears(&server, at, "getCurrentPane", &json!({ "tty": null }));
        let pane = asked.map(|mut said| said["pane"].take());
        assert!(
            pane.as_ref().is_ok_and(|pane| pane["id"] == at.as_str()),
            "{pane:?}"
        );
        pane
    });
    let mut waits = Vec::new();
    for (at, pane) in both.iter().zip(own) {
        let does = json!({ "method": "split", "params": splits(&pane?) });
        waits.push(starts(&server, at, does)?);
    }
    for answer in &waits {
        assert_eq!(heard(answer)?["result"], json!({}));
    }
    for at in &both {
        let own = key(&server, at);
        let mut opened = blocks(&server);
        opened.retain(|block| block["started_by"]["block"]["block"] == own);
        assert_eq!(opened.len(), 1, "{at}: {opened:?}");
        assert_eq!(opened[0]["started_by"]["kind"], "block");
    }
    Ok(())
}

/// The number that a block may ask for in a row holds here too, and is its own.
#[test]
fn a_block_that_asked_for_too_much_splits_nothing_either() -> Tested {
    let server = Server::new();
    let wild = with(&server, "wild", &["sh"]);
    let calm = with(&server, "calm", &["sh"]);
    let pane = |at: &str| -> Tested<Value> {
        let said = hears(&server, at, "getCurrentPane", &json!({}))?;
        Ok(said["pane"].clone())
    };
    let does = json!({
        "fills": server.socket(),
        "block": key(&server, &wild),
        "method": "split",
        "params": splits(&pane(&wild)?),
    });
    let said = starts(&server, &wild, does)?;
    // It asks thousands of times before.
    until_within(SOON * 4, "all it may ask", || said.exists().then_some(()));
    let said = heard(&said)?;
    let why = said["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("too many requests"), "{said}");
    hears(&server, &calm, "split", &splits(&pane(&calm)?))?;
    phux(&server, &["spawn", "--target", &wild, "--", "cat"]).ok();
    Ok(())
}

/// Somebody at a shell of their own, which is in no block.
#[test]
fn it_finds_its_way_and_types() -> Tested {
    let mut server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let socket = server.socket().with_file_name("phux2.sock.tb");
    let socket = socket.to_str().ok_or("no path")?.to_owned();
    let asks = |method: &str, params: Value| -> Tested<Value> {
        let mut said = asks(&socket, method, &params)?;
        assert_eq!(said["error"], Value::Null, "{method}: {said}");
        Ok(said["result"].take())
    };
    let hello = asks("hello", json!({ "protocol": 1 }))?;
    assert_eq!(hello["name"], "phux");
    assert_eq!(
        asks("getCurrentPane", json!({ "tty": null }))?["pane"],
        Value::Null
    );
    let listed = asks("listPanes", json!({ "tty": null }))?["panes"].clone();
    assert_eq!(listed.as_array().map(Vec::len), Some(1), "{listed}");
    let tty = listed[0]["tty"].as_str().ok_or("it has a terminal")?;
    let pane = asks("getCurrentPane", json!({ "tty": tty }))?["pane"].clone();
    assert_eq!(pane["id"], at.as_str());

    // Each on the side that was named, with the part that was asked for.
    for (to, back) in [("left", "right"), ("down", "up")] {
        let command = json!(["cat"]);
        let split = json!({ "from": pane, "direction": to, "command": command, "size": 0.25 });
        asks("split", split)?;
        let beside = |from: &Value, direction: &str| {
            asks("neighbor", json!({ "from": from, "direction": direction }))
        };
        let new = beside(&pane, to)?["pane"].clone();
        assert_ne!(new, Value::Null);
        assert_eq!(beside(&new, back)?["pane"], pane);
    }
    let file = server.home.path().join("typed");
    let line = format!("echo hello >{}\n", file.display());
    asks("sendText", json!({ "pane": at, "text": line }))?;
    // A shell that takes a paste waits for the key.
    phux(&server, &["send-keys", &at, "Enter"]).ok();
    until("it is typed", || {
        let typed = std::fs::read_to_string(&file).ok()?;
        (typed == "hello\n").then_some(())
    });

    let gone =
        json!({ "from": { "id": at, "tab": "another" }, "direction": "left", "command": ["cat"] });
    let refused = self::asks(&socket, "split", &gone)?;
    assert!(refused["error"]["message"].is_string(), "{refused}");
    let refused = self::asks(&socket, "focusPane", &json!({ "pane": at }))?;
    assert!(refused["error"]["message"].is_string(), "{refused}");

    // The next program of the server has it too, and its end leaves nothing.
    phux(&server, &["upgrade"]).ok();
    assert_eq!(
        hears(&server, &at, "getCurrentPane", &json!({}))?["pane"],
        pane
    );
    assert!(server.end().success());
    assert!(!PathBuf::from(&socket).exists());
    Ok(())
}
