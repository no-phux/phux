//! A plugin's program reads the conversation of an agent (`[[talks]]`).

mod claude;

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::ViewOpen;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{self as wire, agent, talk};

use crate::cli::{phux, phux_command, with};
use crate::client::{Client, same};
use crate::page::at;
use crate::person::configure;
use crate::server::{Server, until};

/// Says who it is, what it was asked for and what it has of the agent.
const READS: &str = r#"#!/bin/sh
echo $$ >> ran
read -r begins
echo '{"id":0,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}'
read -r loads
case $loads in *'"sessionId":"ses_1"'*) ;; *) exit 1;; esac
says() { echo '{"method":"session/update","params":{"sessionId":"ses_1","update":{"sessionUpdate":"user_message_chunk","messageId":"1","content":{"type":"text","text":"'"$1"'"}}}}'; }
says "$PHUX_PLUGIN_ID has $ACME_HOME"
echo '{"id":1,"result":{}}'
says ' and more'
exec sleep 600
"#;

const MANIFEST: &str = r#"
id = "acme.reads"
name = "Reads"
version = "0.1.0"
min_phux_version = "0.1.0"
[[talks]]
provider = "acme"
command = ["./reads"]
only_reads = true
env = ["ACME_HOME"]
"#;

fn has_plugin(home: &Path) {
    let folder = home.join("reads");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("phux-plugin.toml"), MANIFEST).unwrap();
    let reads = folder.join("reads");
    fs::write(&reads, READS).unwrap();
    fs::set_permissions(&reads, fs::Permissions::from_mode(0o755)).unwrap();
    set_plugin(home, true);
}

fn set_plugin(home: &Path, enabled: bool) {
    let manifest = home.join("reads/phux-plugin.toml");
    let config = format!(
        "[[plugins]]\nmanifest = \"{}\"\nenabled = {enabled}\n",
        manifest.display()
    );
    configure(home, &config).unwrap();
}

/// The session of the agent at `target`, whose hook says that it is `pid`.
fn opens(server: &Server, client: &mut Client, target: &str, pid: &str) -> BlockKey {
    let args = ["agent", "session", "open", "--json", "--provider", "acme"];
    let mut command = phux_command(server.home.path(), &server.socket());
    command.env("PHUX_AGENT_PID", pid).args(args);
    let opened = command.args(["--native-id", "ses_1", target]).output();
    let opened: serde_json::Value = serde_json::from_slice(&opened.unwrap().stdout).unwrap();
    let alias = opened["resource"].as_str().unwrap().to_owned();
    let view = client.session_view();
    let is_it = |one: &&wire::BlockView| format!("@{}", one.block.alias.0) == alias;
    same(&view.blocks.iter().find(is_it).unwrap().block.key)
}

/// What clients are told of the conversation, if anything.
fn offer(client: &mut Client, session: BlockKey) -> Option<talk::Offer> {
    let view = client.session_view();
    let is_it = |one: &&wire::BlockView| one.block.key == same(&session);
    offered(view.blocks.iter().find(is_it).unwrap())
}

fn offered(block: &wire::BlockView) -> Option<talk::Offer> {
    let detail: agent::Detail = same(block.status.as_ref()?.detail.as_ref()?);
    detail.talk
}

fn looks(client: &mut Client, session: BlockKey) -> StreamId {
    let block = at(client, session);
    let opened = client.ask(|request_id| {
        let open = ViewOpen {
            request_id,
            caller: None,
            block,
            output: talk::CONVERSATION.to_owned(),
            formats: vec![talk::TALK.to_owned()],
            size: None,
            after_log: None,
            after_run: None,
            after: None,
            only_looks: Some(true),
            up: None,
            answers: None,
            scale: None,
            gives_way: None,
            asked_by: None,
        };
        open.into()
    });
    let Ok(ToClient::ViewOpened(opened)) = opened else {
        panic!("that is no answer: {opened:?}");
    };
    opened.stream
}

fn hears(client: &mut Client, stream: StreamId, text: &str) {
    client.until(text, |client| {
        let heard = client.views.get(&stream);
        heard.is_some_and(|view| String::from_utf8_lossy(&view.bytes).contains(text))
    });
}

fn is_running(pid: &str) -> bool {
    let pid = pid.trim().parse().unwrap();
    phux_resource::proc_query::process_start_time(pid).is_some()
        && !phux_resource::proc_query::has_ended(pid)
}

/// The agent in the block, when the test below has it run. Not a program of
/// the system: macOS lets nobody read the environment of its own, like `cat`.
#[test]
fn the_agent() {
    if std::env::var_os("ACME_HOME").is_none() {
        return;
    }
    fs::write("pid", format!("{}\n", std::process::id())).unwrap();
    // Until its terminal is gone.
    drop(std::io::copy(&mut std::io::stdin(), &mut std::io::sink()));
}

#[test]
fn a_plugin_reads_what_was_said_while_someone_looks_and_it_is_on() {
    let home = tempfile::tempdir().unwrap();
    has_plugin(home.path());
    let server = Server::at(home);
    let home = server.home.path();
    let own = std::env::current_exe().unwrap();
    let agent = [own.to_str().unwrap(), "--exact", "talks::the_agent"];
    let pane = with(
        &server,
        "work",
        &[&["env", "ACME_HOME=/there"], &agent[..]].concat(),
    );
    let pid = until("the agent", || {
        let pid = fs::read_to_string(home.join("pid")).ok()?;
        pid.ends_with('\n').then(|| pid.trim().to_owned())
    });
    let mut client = Client::new(&server.socket());
    let sessions = client.host_view().sessions;
    let work = sessions.iter().find(|one| one.session.name == "work");
    client.session = Some(same(&work.unwrap().session.key));
    let ran = home.join("reads/ran");

    // Another program than the one in front is not the agent.
    let other = opens(&server, &mut client, &pane, &std::process::id().to_string());
    looks(&mut client, other);

    let session = opens(&server, &mut client, &pane, &pid);
    let only_read = until("an offer", || offer(&mut client, session));
    assert_eq!(only_read.can, Some(Vec::new()));
    let stream = looks(&mut client, session);
    hears(&mut client, stream, "acme.reads has /there");
    hears(&mut client, stream, " and more");
    let reader = fs::read_to_string(&ran).unwrap();
    assert_eq!(reader.lines().count(), 1, "it read for another program");
    assert_eq!(offer(&mut client, other), None);
    assert!(is_running(&reader));

    set_plugin(home, false);
    phux(&server, &["config", "reload"]).ok();
    hears(&mut client, stream, "was turned off");
    until("its end", || (!is_running(&reader)).then_some(()));
    until("only the terminal", || {
        offer(&mut client, session).is_none().then_some(())
    });
}
