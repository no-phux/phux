//! What a client asks again of the server that took over, because it did not
//! hear the answer of the one before, happens once.

use phux_client_core::blocks::{Ask, Holder, OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::{self as ask, Act, Hold};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{SIGNAL, Signal, TYPED};
use phux_protocol::v2::{self as wire, Open, Private, Reply, Verdict};

use crate::cli::{phux, with};
use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session};
use crate::server::{Server, until};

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
    let block = at(client, block);
    let said = client.ask(|request_id| {
        let sent = ask::SendInput {
            request_id,
            caller: None,
            operation: same(&id),
            block,
            act: Act::Typed,
            input: wire::Opaque::new(TYPED, line.as_bytes().to_vec()),
            quiet_ms: None,
            asked_by: None,
        };
        sent.into()
    });
    matches!(said, Ok(ToClient::Done(_)))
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
    let script = "trap 'echo int >> got' INT; \
         printf '\\033]2;phux-ask[go]:Go on\\033\\\\'; read go; \
         printf '\\033]2;done\\033\\\\'; echo \"go $go\" >> got; \
         while :; do read line && echo \"$line\" >> got; done";
    let opening = command(&["/bin/sh", "-c", script]);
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
