//! The real Claude Code in a pane, read by the plugin for it.
//!
//! `CLAUDE` names it, and the plugin's program has to be built (its README). Its answers come from here: it has a home, a key and a
//! service that are all made up.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

use super::*;
use crate::cli::shows;
use crate::server::built;

const KEY: &str = "sk-ant-api03-made-up-for-a-test-of-phux-0000000000";

fn repo(path: &str) -> PathBuf {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    root.join(path).canonicalize().unwrap()
}

/// Serves the answers of a model, which are all the same, and says where.
fn service() -> String {
    let listens = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listens.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listens.incoming().flatten() {
            std::thread::spawn(move || drop(answer(stream)));
        }
    });
    format!("http://{at}")
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut asks = BufReader::new(stream.try_clone()?);
    let (mut first, mut length) = (String::new(), 0);
    asks.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        asks.read_line(&mut line)?;
        if let Some(says) = line.to_lowercase().strip_prefix("content-length:") {
            length = says.trim().parse().unwrap_or(0);
        }
        if line.trim().is_empty() {
            break;
        }
    }
    std::io::copy(&mut asks.take(length), &mut std::io::sink())?;
    let is_message = first.starts_with("POST /v1/messages") && !first.contains("count_tokens");
    let (kind, body) = if is_message {
        ("text/event-stream", events())
    } else {
        ("application/json", "{\"input_tokens\":1}".to_owned())
    };
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
         Connection: close\r\n\r\n{body}"
    )
}

fn events() -> String {
    let usage = serde_json::json!({ "input_tokens": 1, "output_tokens": 1 });
    let message = serde_json::json!({ "id": format!("msg_{}", uuid::Uuid::new_v4().simple()),
        "type": "message", "role": "assistant", "model": "claude-opus-5-6", "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": usage });
    let all = [
        serde_json::json!({ "type": "message_start", "message": message }),
        serde_json::json!({ "type": "content_block_start", "index": 0,
            "content_block": { "type": "text", "text": "" } }),
        serde_json::json!({ "type": "content_block_delta", "index": 0,
            "delta": { "type": "text_delta", "text": "A made-up answer" } }),
        serde_json::json!({ "type": "content_block_stop", "index": 0 }),
        serde_json::json!({ "type": "message_delta", "usage": { "output_tokens": 3 },
            "delta": { "stop_reason": "end_turn", "stop_sequence": null } }),
        serde_json::json!({ "type": "message_stop" }),
    ];
    let line = |one: &serde_json::Value| {
        format!("event: {}\ndata: {one}\n\n", one["type"].as_str().unwrap())
    };
    all.iter().map(line).collect()
}

/// A home where Claude Code asks nothing before it begins.
fn settle(home: &Path) {
    let work = home.join("work");
    fs::create_dir(&work).unwrap();
    let work = work.canonicalize().unwrap();
    let approved = &KEY[KEY.len() - 20..];
    let known = serde_json::json!({ "hasCompletedOnboarding": true, "theme": "dark",
        "customApiKeyResponses": { "approved": [approved], "rejected": [] },
        "projects": { work.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
    fs::create_dir(home.join("claude")).unwrap();
    fs::write(home.join("claude/.claude.json"), known.to_string()).unwrap();
    let start = format!(
        "#!/bin/sh\ncd '{}'\nexport CLAUDE_CONFIG_DIR='{}' ANTHROPIC_API_KEY={KEY} \
         ANTHROPIC_BASE_URL={} PHUX_AGENT_PHUX_BIN='{}' DISABLE_AUTOUPDATER=1 \
         CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1\nexec '{}' --plugin-dir '{}' \"$@\"\n",
        work.display(),
        home.join("claude").display(),
        service(),
        built("phux").display(),
        std::env::var("CLAUDE").unwrap(),
        repo("integrations/claude").display(),
    );
    fs::write(home.join("c"), start).unwrap();
    fs::set_permissions(home.join("c"), fs::Permissions::from_mode(0o755)).unwrap();
    let manifest = repo("plugins/claude-talk/phux-plugin.toml");
    let config = format!(
        "[[plugins]]\nmanifest = \"{}\"\nenabled = true\n",
        manifest.display()
    );
    configure(home, &config).unwrap();
}

/// Types a line and sends it once it is there: with Enter at once Claude Code
/// takes it for a paste, which Enter does not send.
fn types(server: &Server, pane: &str, text: &str) {
    let on_screen = || {
        let screen = phux(server, &["snapshot", pane]).out;
        // A long line goes on in the next row.
        let screen: String = screen.split_whitespace().collect();
        screen
            .matches(&text.split_whitespace().collect::<String>())
            .count()
    };
    let had = on_screen();
    phux(server, &["send-keys", pane, text]).ok();
    until("what was typed", || (on_screen() > had).then_some(()));
    phux(server, &["send-keys", pane, "Enter"]).ok();
}

/// The sessions that can be read, and how many there are. From one view, as a
/// session can end at any time.
fn sessions(client: &mut Client) -> (Vec<BlockKey>, usize) {
    let view = client.session_view();
    let is_agent =
        |one: &&wire::BlockView| serde_json::to_string(one).unwrap().contains("phux.agent");
    let all: Vec<_> = view.blocks.iter().filter(is_agent).collect();
    let open = all.iter().filter(|one| offered(one).is_some());
    (open.map(|one| same(&one.block.key)).collect(), all.len())
}

/// The only one that can be read, once that is another than `had`.
fn readable(client: &mut Client, had: Option<BlockKey>) -> BlockKey {
    until("a conversation that can be read", || {
        let (open, _) = sessions(client);
        (open.len() == 1 && open.first().copied() != had).then(|| open[0])
    })
}

/// Says what the pane shows when the test fails.
struct Screen<'a>(&'a Server, &'a str);

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let shows = phux(self.0, &["snapshot", self.1]).out;
            std::io::stderr().write_all(shows.as_bytes()).ok();
        }
    }
}

/// What is said now, in full.
fn heard(client: &Client, stream: StreamId) -> String {
    String::from_utf8_lossy(&client.views[&stream].bytes).into_owned()
}

#[test]
#[ignore = "needs Claude Code, named by CLAUDE, and the plugin's program"]
fn the_conversation_of_claude_code_is_the_one_in_front() {
    let home = tempfile::tempdir().unwrap();
    settle(home.path());
    let server = Server::at(home);
    let home = server.home.path();
    let pane = with(&server, "work", &["sh"]);
    let _screen = Screen(&server, &pane);
    let mut client = Client::new(&server.socket());
    let views = client.host_view().sessions;
    let work = views.iter().find(|one| one.session.name == "work");
    client.session = Some(same(&work.unwrap().session.key));

    let begin = format!("{}; echo left $((1 + 1))", home.join("c").display());
    types(&server, &pane, &begin);
    let first = readable(&mut client, None);
    let stream = looks(&mut client, first);
    types(&server, &pane, "First words");
    hears(&mut client, stream, "First words");
    hears(&mut client, stream, "A made-up answer");

    // Another one that it starts has the pane's newest session meanwhile, and is
    // not taken for this one.
    types(
        &server,
        &pane,
        &format!("!{} -p Nested", home.join("c").display()),
    );
    until("the other one's session", || {
        (sessions(&mut client).1 == 2).then_some(())
    });
    hears(&mut client, stream, "-p Nested");
    until("the first one again", || {
        (sessions(&mut client).0 == [first]).then_some(())
    });

    types(&server, &pane, "/clear");
    let second = readable(&mut client, Some(first));
    let stream = looks(&mut client, second);
    types(&server, &pane, "Second words");
    hears(&mut client, stream, "Second words");
    assert!(!heard(&client, stream).contains("First words"));

    types(&server, &pane, "/exit");
    until("its end", || {
        sessions(&mut client).0.is_empty().then_some(())
    });
    shows(&server, &pane, "left 2");
    let resume = format!("{} --continue", home.join("c").display());
    types(&server, &pane, &resume);
    let third = readable(&mut client, None);
    let stream = looks(&mut client, third);
    hears(&mut client, stream, "Second words");
    types(&server, &pane, "Third words");
    hears(&mut client, stream, "Third words");
    shows(&server, &pane, "Third words");
}
