//! What a client asks again of the server that took over, because it did not
//! hear the answer of the one before, happens once.

use std::process::Child;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use phux_client_core::blocks::{Ask, Holder, OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2::client::{self as ask, Act, Hold, Target};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::terminal::{NOTIFY, NOTIFY_BODY, SIGNAL, Signal, TYPED};
use phux_protocol::v2::{self as wire, Open, Private, Reply, Verdict};

use crate::box_there::Any;
use crate::cli::{Said, claude, phux, phux_command, starts, with};
use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session, state};
use crate::server::{Server, until};

/// How often a person who types strikes a key.
const EVERY: Duration = Duration::from_millis(100);

mod hangs_up;

type Tested = Result<(), Box<dyn std::error::Error>>;

fn upgrade(server: &Server) {
    let said = phux(server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
}

fn at(client: &Client, block: BlockKey) -> wire::BlockRef {
    wire::BlockRef {
        host: same(&client.host),
        block: same(&block),
    }
}

/// What this server says became of a line that is typed.
fn types(client: &mut Client, block: BlockKey, id: OperationId, line: &str) -> bool {
    matches!(
        types_for(client, (block, None), id, line),
        Ok(ToClient::Done(_))
    )
}

/// The same for one run of the block alone.
fn types_for(
    client: &mut Client,
    (block, run): (BlockKey, Option<wire::RunId>),
    id: OperationId,
    line: &str,
) -> Result<ToClient, Failed> {
    let block = at(client, block);
    client.ask(|request_id| {
        let sent = ask::SendInput {
            request_id,
            caller: None,
            operation: same(&id),
            block,
            act: Act::Typed,
            input: wire::Opaque::new(TYPED, line.as_bytes().to_vec()),
            quiet_ms: None,
            for_reader: None,
            run,
            asked_by: None,
        };
        sent.into()
    })
}

fn answers(client: &mut Client, block: BlockKey, id: OperationId, asked: &Ask) -> bool {
    let block = at(client, block);
    let said = client.ask(|request_id| {
        let answer = ask::AskAnswer {
            request_id,
            caller: None,
            block,
            ask: same(&asked.id),
            revision: asked.revision,
            operation: same(&id),
            reply: Box::new(Private(Open::Known(Reply::Text("yes".to_owned())))),
            asked_by: None,
        };
        answer.into()
    });
    matches!(said, Ok(ToClient::Answered(said)) if said.verdict == Verdict::Taken)
}

fn interrupts(client: &mut Client, block: BlockKey, id: OperationId) -> bool {
    let said = client.signal(block, SIGNAL, Signal::Interrupt, id, false);
    matches!(said, Ok(ToClient::BlockResult(_)))
}

#[test]
fn a_program_gets_it_once() -> Tested {
    let server = Server::new();
    let got = server.home.path().join("got");
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    // Only an agent that reads keys gets an answer typed.
    let script = "stty -icanon; trap 'echo int >> got' INT; \
         printf '\\033]2;phux-ask[go]:Go on\\033\\\\'; read go; \
         printf '\\033]2;done\\033\\\\'; echo \"go $go\" >> got; \
         while :; do read line && echo \"$line\" >> got; done";
    let opening = command(&[&claude(&server), "-c", script]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let question = |client: &Client| {
        let live = client.mirror.view()?.live_of(block)?;
        live.asks.first().cloned()
    };
    client.until("a question", |client| question(client).is_some());
    let asked = question(&client).ok_or("no question")?;
    let has = |all: &str| {
        until(all, || {
            (std::fs::read_to_string(&got).ok()? == all).then_some(())
        });
    };

    let ids = [(); 3].map(|()| OperationId::from_bytes(rand_bytes()));
    let all = |client: &mut Client, step: &dyn Fn(&str)| {
        assert!(answers(client, block, ids[0], &asked));
        step("go yes\n");
        assert!(types(client, block, ids[1], "a line\r"));
        step("go yes\na line\n");
        assert!(interrupts(client, block, ids[2]));
        step("go yes\na line\nint\n");
    };
    all(&mut client, &has);
    drop(client);
    // The second one has it from the first, and has to pass it on.
    for _ in 0..2 {
        upgrade(&server);
        let mut client = Client::new(&server.socket());
        all(&mut client, &|_| ());
    }
    // What comes after all of them is next in the file.
    let mut client = Client::new(&server.socket());
    let last = OperationId::from_bytes(rand_bytes());
    assert!(types(&mut client, block, last, "last\r"));
    has("go yes\na line\nint\nlast\n");
    Ok(())
}

/// A question that somebody asked for a program stays open, and a note is not
/// said a second time.
#[test]
fn a_question_stays_and_a_note_is_told_once() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let tab = OpenTab::of(command(&["cat"]));
    let block = made(&client.done(&Request::open_tab(work, None, &tab)));
    let asks = ["ask", "--json", "--id", "deploy", "work", "Go on?"];
    assert_eq!(phux(&server, &asks).code, Some(0));
    let says = |client: &mut Client, id: OperationId, title: &str| -> Tested {
        let to = Target::Block(at(client, block));
        let body = serde_json::to_vec(&serde_json::json!({"title": title}))?;
        let note = wire::Opaque::new(NOTIFY_BODY, body);
        let said = client.call(to, NOTIFY, note, id, false);
        said.map_err(|no| no.message)?;
        Ok(())
    };
    let id = OperationId::from_bytes(rand_bytes());
    client.watch(work);
    says(&mut client, id, "first")?;
    client.until("the note", |client| !client.said.is_empty());
    drop(client);

    upgrade(&server);
    let mut client = Client::new(&server.socket());
    client.watch(work);
    client.until("the question", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        live.is_some_and(|live| live.asks.iter().any(|ask| ask.title == "Go on?"))
    });
    says(&mut client, id, "first")?;
    says(&mut client, OperationId::from_bytes(rand_bytes()), "second")?;
    client.until("the next note", |client| !client.said.is_empty());
    let (_, _, body) = &client.said[0];
    assert!(String::from_utf8_lossy(&body.bytes).contains("second"));
    Ok(())
}

/// What is on record is known to the next server anyway.
#[test]
fn a_program_is_started_and_ended_once() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let spawn = [
        "spawn",
        "--json",
        "--session",
        "work",
        "--idempotency-key",
        "0123456789abcdef0123456789abcdef",
        "--",
        "cat",
    ];
    let first = phux(&server, &spawn).json();
    upgrade(&server);
    let again = phux(&server, &spawn).json();
    assert_eq!(again["terminal_id"], first["terminal_id"]);
    assert_eq!(again["replayed"], true);

    let kill = [
        "kill",
        "--json",
        "--yes",
        "--idempotency-key",
        "fedcba9876543210fedcba9876543210",
        "work",
    ];
    phux(&server, &kill).json();
    upgrade(&server);
    phux(&server, &kill).json();
    // The name means another session by now, and that one stays.
    let other = with(&server, "work", &["cat"]);
    phux(&server, &kill).refusal();
    phux(&server, &["snapshot", "--json", &other]).json();
}

/// One who alone types for a while does so after it too, and one who holds it
/// for as long as it is connected has to take it again.
#[test]
fn who_alone_may_type_for_a_while_still_does() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut open = || {
        let tab = OpenTab::of(command(&["cat"]));
        made(&client.done(&Request::open_tab(work, None, &tab)))
    };
    let (short, long) = (open(), open());
    client
        .lease(short, Hold::Take, None)
        .map_err(|no| no.message)?;
    client
        .lease(long, Hold::Take, Some(60_000))
        .map_err(|no| no.message)?;
    drop(client);
    upgrade(&server);
    let mut client = Client::new(&server.socket());
    client.watch(work);
    let view = client.mirror.view().ok_or("no view")?;
    let is_held = |block| {
        view.live_of(block)
            .is_some_and(|live| live.typed_by(None) != Holder::Nobody)
    };
    assert!(!is_held(short));
    assert!(is_held(long));
    Ok(())
}

/// The prompt waits while someone types, and the agent ends meanwhile.
#[test]
fn a_prompt_that_waited_is_no_command_for_the_shell() {
    let server = Server::new();
    let claude = claude(&server);
    let ran = server.home.path().join("ran");
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let opening = command(&["/usr/bin/env", "bash", "--norc", "-i"]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let id = || OperationId::from_bytes(rand_bytes());
    let start = format!("{claude} -c 'stty -icanon; read x; echo en''ded'\r");
    assert!(types(&mut client, block, id(), &start));
    let is_there = || {
        let shown = phux(&server, &["agent", "show", "--json", "work"]).json();
        shown["agents"][0]["agent"]["id"] == "claude"
    };
    until("it is seen", || is_there().then_some(()));
    let (next, turns) = mpsc::channel();
    let said = std::thread::scope(|scope| {
        // By itself, as a program that starts beside it may take longer than the quiet.
        let client = &mut client;
        scope.spawn(move || {
            let mut goes_on = |first, key| {
                types(client, block, id(), first);
                while turns.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
                    types(client, block, id(), key);
                }
            };
            goes_on("x", "x");
            // The line is wiped, so that the shell has none.
            goes_on("\r", "\u{15}");
        });
        let prompt = scope.spawn(|| {
            let text = format!("touch {}", ran.display());
            let args = [
                "agent",
                "prompt",
                "--json",
                "--when-quiet",
                "1s",
                "--timeout",
                "20s",
            ];
            phux(&server, &[&args[..], &["work", &text]].concat())
        });
        for _ in 0..20 {
            assert!(is_there());
        }
        next.send(()).unwrap();
        until("it is gone", || (!is_there()).then_some(()));
        let said = prompt.join().unwrap();
        drop(next);
        said
    });
    assert_ne!(said.code, Some(0), "{said:?}");
    let after = server.home.path().join("after");
    types(
        &mut client,
        block,
        id(),
        &format!("touch {}\r", after.display()),
    );
    until("the shell is there", || after.exists().then_some(()));
    assert!(!ran.exists(), "the shell ran the prompt");
}

/// Only a wait is patient with another computer that went away.
#[test]
fn what_is_no_wait_gives_up_on_a_computer_that_is_gone() {
    let (near, mut far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["chat", "new", "talk"]);
    let mut client = Client::new(&far.socket());
    let work = session(&mut client, "work");
    let opening = command(&["/bin/cat"]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let at = far.does(&["ls", "work", "--json"]);
    let at: serde_json::Value = serde_json::from_str(&at).unwrap();
    let at = format!("box/{}", at["blocks"][0]["at"].as_str().unwrap());
    let keys = [
        "send-keys",
        "--when-quiet",
        "2s",
        "--timeout",
        "10s",
        &at,
        "x",
    ];
    let said = [&["chat", "read", "--wait", "box/talk"][..], &keys].map(|args| {
        let mut command = near.command(args);
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
        command.spawn().unwrap()
    });
    // Someone types there until both have begun to wait.
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(3) {
        let id = OperationId::from_bytes(rand_bytes());
        assert!(types(&mut client, block, id, "x"));
    }
    let gone = Instant::now();
    if let Any::Two(server) = &mut far {
        assert!(server.end().success());
    }
    for said in said {
        let said = Said::of(said.wait_with_output().unwrap());
        assert_ne!(said.code, Some(0), "{said:?}");
    }
    assert!(gone.elapsed() < Duration::from_secs(20), "{gone:?}");
}

/// Whoever waits for a text or for an end only reads, and so reads on.
#[test]
fn a_wait_goes_on_over_an_upgrade() -> Tested {
    let server = Server::new();
    let script = "read line; echo \"$line\"; read line; exit 7";
    let pane = with(&server, "work", &["/bin/sh", "-c", script]);
    // They have no time limit of their own: it would hold for the upgrades too.
    let waits =
        |args: &[&str]| starts(phux_command(server.home.path(), &server.socket()).args(args));
    let text = waits(&["wait", "--until", "at last", &pane])?;
    let end = waits(&["resource", "wait", "--json", &pane])?;
    for _ in 0..3 {
        upgrade(&server);
    }
    let said = |mut wait: Child| {
        until("it ends", || wait.try_wait().ok()?);
        wait.wait_with_output().map(Said::of)
    };
    phux(&server, &["send-keys", &pane, "at last", "Enter"]).ok();
    said(text)?.ok();
    phux(&server, &["send-keys", &pane, "and now", "Enter"]).ok();
    assert_eq!(said(end)?.json()["exit"]["status"], 7);
    Ok(())
}

/// A client that was away sends what it kept. Another program may be there.
#[test]
fn what_was_typed_for_a_run_goes_into_no_other() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let mut opening = command(&["/bin/cat"]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    let seen = |client: &Client| {
        let block = client.mirror.view().and_then(|view| view.block(block));
        let block = block.ok_or("no block")?;
        let run = block.run.as_ref().ok_or("no run")?;
        Ok::<_, &str>((block.revision, wire::RunId(run.id.0)))
    };
    let id = || OperationId::from_bytes(rand_bytes());
    client.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let (_, first) = seen(&client)?;
    let said = types_for(&mut client, (block, Some(first)), id(), "one\n\u{4}");
    assert!(matches!(said, Ok(ToClient::Done(_))), "{said:?}");
    client.until("its end", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let (revision, _) = seen(&client)?;
    client.done(&Request::run_again(block, revision, None));
    client.until("again", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let (_, now) = seen(&client)?;
    let no = types_for(&mut client, (block, Some(first)), id(), "lost\n");
    let no = no.err().and_then(|no| no.refusal).ok_or("it was typed")?;
    assert_eq!(no.reason, "other_run");
    let said = types_for(&mut client, (block, Some(now)), id(), "two\n");
    assert!(matches!(said, Ok(ToClient::Done(_))), "{said:?}");
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "two");
    assert!(!client.views[&view].text().contains("lost"));
    Ok(())
}
