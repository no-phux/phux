use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use phux_client::testkit::{ScriptSpec, ScriptedServer};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::Installed;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;
use crate::stdio::serve_until_replaced;

/// What a 2.0 server answers a 1.x `HELLO`, word for word.
const NEWER: &str = "incompatible protocol: client offered 1.4.0, server requires 2.x; update phux \
                     there; a program started before an update keeps the old version until it is \
                     started again";

/// An installed `phux` of protocol `major` whose tool server answers every
/// request with its method, and notes each message it was sent.
fn install(dir: &Path, major: u16) -> std::io::Result<std::ffi::OsString> {
    let path = dir.join("phux");
    let script = format!(
        r#"#!/bin/sh
if [ -e '{hang}' ]; then exec sleep 60; fi
if [ "$1" = runtime-info ]; then echo '{{"protocol":{{"major":{major}}}}}'; exit; fi
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  id=$(printf '%s' "$line" | sed -nE 's/.*"id":("[^"]*"|[0-9]+).*/\1/p')
  method=$(printf '%s' "$line" | sed -n 's/.*"method":"\([^"]*\)".*/\1/p')
  [ "$method" = quit ] && exit
  [ -n "$id" ] && echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"from\":\"$method\"}}}}"
done
"#,
        log = dir.join("log").display(),
        hang = dir.join("hang").display(),
    );
    std::fs::write(&path, script)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path.into_os_string())
}

/// A server on `socket` that refuses every `HELLO` in `message`'s words.
fn refusing(socket: &Path, message: &'static str) -> std::io::Result<()> {
    let listener = tokio::net::UnixListener::bind(socket)?;
    tokio::spawn(async move {
        loop {
            let spec = ScriptSpec::new().refuse_hello(ErrorCode::VersionIncompatible, message);
            ScriptedServer::accept(&listener, spec).await;
        }
    });
    Ok(())
}

fn installed(programs: Vec<std::ffi::OsString>, socket: std::path::PathBuf) -> Installed {
    Installed {
        programs,
        socket,
        successor: false,
    }
}

/// A running tool server whose one tool reads `socket`.
struct Session {
    input: tokio::io::DuplexStream,
    output: tokio::io::Lines<BufReader<tokio::io::DuplexStream>>,
}

impl Session {
    fn start(installed: Installed) -> Self {
        let (input, reader) = tokio::io::duplex(1 << 16);
        let (writer, output) = tokio::io::duplex(1 << 16);
        let socket = installed.socket.clone();
        let dispatcher: crate::Dispatcher = Arc::new(move |name, _| {
            if name == "local" {
                return Box::pin(async { Ok(json!({ "from": "this build" })) });
            }
            let socket = socket.clone();
            Box::pin(async move {
                let state = phux_client::state::get_state(&socket).await;
                state
                    .map(|_| json!({ "from": "this build" }))
                    .map_err(|err| crate::tools::transport_error(&err, &socket, "phux_ls"))
            })
        });
        tokio::spawn(async move {
            serve_until_replaced(BufReader::new(reader), writer, dispatcher, &installed).await
        });
        let output = BufReader::new(output).lines();
        Self { input, output }
    }

    async fn ask(&mut self, message: &Value) -> Tested {
        let line = format!("{message}\n");
        Ok(self.input.write_all(line.as_bytes()).await?)
    }

    async fn hear(&mut self) -> Tested<Value> {
        let line = tokio::time::timeout(Duration::from_secs(20), self.output.next_line());
        let line = line.await??.ok_or("the tool server ended")?;
        Ok(serde_json::from_str(&line)?)
    }

    async fn request(&mut self, id: u32, name: &str) -> Tested {
        self.ask(&json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": {} } }))
            .await
    }

    async fn call(&mut self, id: u32) -> Tested<Value> {
        self.request(id, "phux_ls").await?;
        self.hear().await
    }
}

fn error(answer: &Value) -> &Value {
    &answer["result"]["structuredContent"]["error"]
}

/// An agent keeps the tool server it started with. When the phux server moves
/// to 2.0 under it, the first refused call brings in the phux installed now,
/// greeted as the agent greeted this one, and it answers from then on.
#[tokio::test]
async fn an_agent_tool_from_before_the_flip_recovers() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux.sock");
    refusing(&socket, NEWER)?;
    let programs = vec!["/nonexistent/phux".into(), install(dir.path(), 2)?];
    let mut session = Session::start(installed(programs, socket));

    let initialize = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": { "clientInfo": { "name": "agent" } } });
    session.ask(&initialize).await?;
    let greeted = session.hear().await?;
    assert_eq!(greeted["result"]["serverInfo"]["name"], "phux");
    let refused = session.call(1).await?;
    assert_eq!(refused["id"], 1);
    assert_eq!(error(&refused)["code"], "phux_updated", "{refused}");
    let changed = session.hear().await?;
    assert_eq!(changed["method"], "notifications/tools/list_changed");

    assert_eq!(session.call(2).await?["result"]["from"], "tools/call");
    let list = json!({ "jsonrpc": "2.0", "id": "l", "method": "tools/list" });
    session.ask(&list).await?;
    let listed = session.hear().await?;
    assert_eq!(listed["id"], "l");
    assert_eq!(listed["result"]["from"], "tools/list");
    let log = std::fs::read_to_string(dir.path().join("log"))?;
    let heard: Vec<_> = log.lines().collect();
    assert!(
        heard[0].contains("initialize") && heard[0].contains("agent"),
        "{log}"
    );
    assert!(heard[1].contains("notifications/initialized"), "{log}");
    assert!(
        !log.contains(r#""id":1,"#),
        "the refused call is not repeated: {log}"
    );

    // Were it to end, what it was asked is answered and the next call brings
    // it back.
    session
        .ask(&json!({ "jsonrpc": "2.0", "id": 9, "method": "quit" }))
        .await?;
    let unanswered = session.hear().await?;
    assert_eq!(unanswered["id"], 9);
    assert!(unanswered["error"]["message"].is_string(), "{unanswered}");
    let again = session.call(10).await?;
    assert_eq!(error(&again)["code"], "phux_updated");
    Ok(())
}

/// With no newer phux installed the call says so, names what is there, and
/// leaves the server alone.
#[tokio::test]
async fn with_only_an_old_phux_installed_the_tool_says_what_to_update() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux.sock");
    refusing(&socket, NEWER)?;
    let programs = vec![install(dir.path(), 1)?];
    let mut session = Session::start(installed(programs, socket));
    for id in [1, 2] {
        let answer = session.call(id).await?;
        let text = answer.to_string();
        assert!(text.contains("still speaks protocol 1"), "{text}");
        assert!(text.contains("update phux on this computer"), "{text}");
        assert!(!text.contains("kill") && !text.contains("stop"), "{text}");
    }
    Ok(())
}

/// Another host's refusal, quoted in a failure, moves nothing: this server
/// still speaks to this build. Neither does an older server's.
#[tokio::test]
async fn only_its_own_newer_server_hands_the_session_over() -> Tested {
    let dir = tempfile::tempdir()?;
    let programs = vec![install(dir.path(), 2)?];
    let older = dir.path().join("older.sock");
    refusing(
        &older,
        "incompatible protocol: client offered 1.4.0, server requires 0.9.x; no",
    )?;
    let installed = installed(programs, older);
    assert!(installed.take_over(NEWER, None).await.is_none());
    let gone = Installed {
        socket: dir.path().join("gone.sock"),
        ..installed
    };
    assert!(gone.take_over(NEWER, None).await.is_none());
    assert!(gone.take_over("no such pane", None).await.is_none());
    Ok(())
}

/// Agents call tools in parallel: every call the server refused gets the same
/// answer, not only the one that brought the new phux in.
#[tokio::test]
async fn every_call_refused_at_the_switch_is_told_to_call_again() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux.sock");
    refusing(&socket, NEWER)?;
    let programs = vec![install(dir.path(), 2)?];
    let mut session = Session::start(installed(programs, socket));
    for id in 1..=5 {
        session.request(id, "phux_ls").await?;
    }
    let mut told = std::collections::BTreeSet::new();
    let mut changed = 0;
    while told.len() < 5 {
        let answer = session.hear().await?;
        if answer["method"] == "notifications/tools/list_changed" {
            changed += 1;
            continue;
        }
        assert_eq!(error(&answer)["code"], "phux_updated", "{answer}");
        told.insert(answer["id"].as_u64());
    }
    assert!(changed <= 1, "the tools changed once");
    Ok(())
}

/// An installed phux that hangs costs the refused call its wait and no other
/// call anything. A waiting call can still be cancelled.
#[tokio::test]
async fn a_hanging_phux_holds_up_no_other_call() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux.sock");
    refusing(&socket, NEWER)?;
    let programs = vec![install(dir.path(), 2)?];
    std::fs::write(dir.path().join("hang"), "")?;
    let mut session = Session::start(installed(programs, socket));
    session.request(1, "phux_ls").await?;
    // Let the refusal come in, so the hanging phux is what is waited for.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let asked = std::time::Instant::now();
    session.request(2, "local").await?;
    assert_eq!(session.hear().await?["id"], 2);
    session
        .ask(
            &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": 1 } }),
        )
        .await?;
    let cancelled = session.hear().await?;
    assert_eq!(cancelled["id"], 1);
    assert!(cancelled["error"].is_object(), "{cancelled}");
    assert!(asked.elapsed() < Duration::from_secs(5), "waited for it");
    Ok(())
}

/// A successor the server refuses as well was started by a phux whose own
/// tool server is old. It starts nothing: its `phux` would start it again.
#[tokio::test]
async fn a_successor_never_starts_another() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux.sock");
    refusing(&socket, NEWER)?;
    let programs = vec![install(dir.path(), 2)?];
    let mut session = Session::start(Installed {
        successor: true,
        ..installed(programs, socket)
    });
    for id in [1, 2] {
        let text = session.call(id).await?.to_string();
        assert!(text.contains("incomplete"), "{text}");
        assert!(text.contains("reinstall phux"), "{text}");
        assert!(!text.contains("call the tool again"), "{text}");
    }
    assert!(!dir.path().join("log").exists(), "it started a phux");
    Ok(())
}
