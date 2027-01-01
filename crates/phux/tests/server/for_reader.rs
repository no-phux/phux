//! Input that is for an agent, and for nothing else that may read there.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::{Act, SendInput};
use phux_protocol::v2::terminal::TYPED;
use phux_protocol::v2::{self as wire};
use serde_json::{Value, json};

use crate::cli::{claude, phux};
use crate::client::{Client, rand_bytes, same};
use crate::creators::{announce, block_id, list_done, named, register};
use crate::door::Door;
use crate::life::{command, made, session};
use crate::server::{Server, until};

fn new_id() -> OperationId {
    OperationId::from_bytes(rand_bytes())
}

/// What the server says of input for this agent, or for anyone: nothing when it
/// was taken, and the reason when it was not.
fn send(
    client: &mut Client,
    (block, id): (BlockKey, OperationId),
    input: &wire::Opaque,
    agent: Option<&str>,
) -> Result<(), String> {
    let block = wire::BlockRef {
        host: same(&client.host),
        block: same(&block),
    };
    let said = client.ask(|request_id| {
        let sent = SendInput {
            request_id,
            caller: None,
            operation: same(&id),
            block,
            act: Act::Program,
            input: input.clone(),
            quiet_ms: None,
            for_reader: agent.map(str::to_owned),
            run: None,
            asked_by: None,
        };
        sent.into()
    });
    match said {
        Ok(_) => Ok(()),
        Err(no) => Err(no.refusal.unwrap().reason),
    }
}

/// The agent may have ended since the sender looked, and a shell would run what
/// was meant for it.
#[test]
fn a_terminal_takes_input_only_for_the_agent_that_reads_there() {
    let server = Server::new();
    let claude = claude(&server);
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let opening = command(&["/usr/bin/env", "bash", "--norc", "-i"]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let file = |name: &str| server.home.path().join(name);
    let touch = |name| {
        let line = format!("touch {}\r", file(name).display());
        wire::Opaque::new(TYPED, line.into_bytes())
    };
    let id = new_id();
    let mut to = |id, input: &wire::Opaque, agent| send(&mut client, (block, id), input, agent);
    let no_reader = Err("no_reader".to_owned());
    assert_eq!(to(id, &touch("shell"), Some("claude")), no_reader);

    let start = format!(
        "{claude} -c 'stty -icanon; read x; echo \"$x\" > {}'\r",
        file("read").display()
    );
    let start = wire::Opaque::new(TYPED, start.into_bytes());
    assert_eq!(to(new_id(), &start, None), Ok(()));
    until("it is seen", || {
        let shown = phux(&server, &["agent", "show", "--json", "work"]).json();
        (shown["agents"][0]["agent"]["id"] == "claude").then_some(())
    });
    assert_eq!(to(new_id(), &touch("other"), Some("codex")), no_reader);
    // It was refused, and stays that.
    assert_eq!(to(id, &touch("shell"), Some("claude")), no_reader);
    let hello = wire::Opaque::new(TYPED, b"hello\r".to_vec());
    until("it reads keys", || {
        to(new_id(), &hello, Some("claude")).ok()
    });
    // The file is there before its line.
    let read = until("it read", || {
        let read = std::fs::read_to_string(file("read")).ok()?;
        read.ends_with('\n').then_some(read)
    });
    assert_eq!(read, "hello\n");

    assert_eq!(to(new_id(), &touch("after"), None), Ok(()));
    until("the shell reads", || file("after").exists().then_some(()));
    assert!(!file("shell").exists() && !file("other").exists());
}

/// A room that takes text: its program, what that heard, and its block.
fn room(server: &Server, client: &mut Client, converses: bool) -> (Door, [Value; 2], BlockKey) {
    let mut said: Value = serde_json::from_str(&register("acme.rooms", None)).unwrap();
    let flavor = &mut said["declaration"]["flavors"][0];
    flavor["input"] = json!(["text/plain"]);
    flavor["facts"]["controllable"] = json!(true);
    flavor["facts"]["converses"] = json!(converses);
    let mut door = Door::open(&server.socket());
    door.send_line(&said.to_string());
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    client.until("the room", |client| named(client, "Release plan").is_some());
    let block = named(client, "Release plan").unwrap().key;
    (door, [ready, announced], block)
}

/// Its creator says nothing of an agent, and so it is sent nothing for one.
#[test]
fn a_block_without_agents_takes_nothing_for_one() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let (mut door, _, block) = room(&server, &mut client, false);
    let text = wire::Opaque::new("text/plain", b"hello".to_vec());
    let said = send(&mut client, (block, new_id()), &text, Some("claude"));
    assert_eq!(said, Err("not_supported".to_owned()));
    assert!(door.is_quiet());
}

/// A block that is an agent itself says which, and gets what is for it.
#[test]
fn a_block_that_is_an_agent_takes_what_is_for_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let (mut door, [ready, announced], block) = room(&server, &mut client, true);
    let text = wire::Opaque::new("text/plain", b"hello".to_vec());
    let about = |what: &str, with: Value| {
        let mut message = json!({
            "type": what, "block": block_id(&announced), "generation": ready["generation"],
            "run": announced["answer"]["ok"]["new"]["run"],
        });
        message
            .as_object_mut()
            .unwrap()
            .extend(with.as_object().unwrap().clone());
        message.to_string()
    };
    let mut to = |agent: &str| send(&mut client, (block, new_id()), &text, Some(agent));
    assert_eq!(to("claude"), Err("no_reader".to_owned()));

    let status = json!({"activity": "idle", "detail": {"agent": "claude"}});
    door.send_line(&about("block_status", status));
    let is_sent = std::thread::scope(|scope| {
        scope.spawn(|| {
            let sent = door.until_type("block_input");
            assert_eq!(sent["input"].get("for_reader"), None);
            let taken = json!({"operation": sent["input"]["operation"], "verdict": "taken"});
            door.send_line(&about("input_taken", taken));
        });
        until("it is known", || match to("claude") {
            Err(why) if why == "no_reader" => None,
            said => Some(said),
        })
    });
    assert_eq!(is_sent, Ok(()));
    assert_eq!(to("codex"), Err("no_reader".to_owned()));
}

/// A program may say itself what it is. What it said does not hold for the
/// shell that is there after it.
#[test]
fn what_a_program_says_it_is_ends_with_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let opening = command(&["/usr/bin/env", "bash", "--norc", "-i"]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let typed = |text: &str| wire::Opaque::new(TYPED, text.as_bytes().to_vec());
    let mut to = |text: &str, agent| send(&mut client, (block, new_id()), &typed(text), agent);
    let says = r"printf '\033]7501;state=idle:app=mytool\033\\'";
    let seen = || {
        until("it is seen", || {
            let shown = phux(&server, &["agent", "show", "--json", "work"]).json();
            (shown["agents"][0]["agent"]["id"] == "mytool").then_some(())
        });
    };
    let runs = format!("sh -c \"{says}; read -r x\"\r");
    assert_eq!(to(&runs, None), Ok(()));
    seen();
    assert_eq!(to("go\r", Some("mytool")), Ok(()));
    let after = server.home.path().join("after");
    assert_eq!(to(&format!("touch {}\r", after.display()), None), Ok(()));
    until("the shell reads", || after.exists().then_some(()));
    seen();
    assert_eq!(to("exit\r", Some("mytool")), Err("no_reader".to_owned()));

    // Nor is a shell an agent because it prints the same.
    assert_eq!(
        to(&format!("{says}; touch {}2\r", after.display()), None),
        Ok(())
    );
    let again = server.home.path().join("after2");
    until("it said so", || again.exists().then_some(()));
    seen();
    assert_eq!(to("exit\r", Some("mytool")), Err("no_reader".to_owned()));
}
