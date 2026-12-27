//! What a person read is what their yes starts, for a block of any kind.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, FlavorName, FlavorRef, OnEnd, Opaque, RunState};
use phux_core::{OperationId, Revision};
use phux_creator_kit::toy::Echo;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::ViewOpen;
use phux_protocol::v2::server::ToClient;
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Creator, CreatorPort, Declaration, Local, Refused, Resume, Review,
    Start, StartFailed, StartSummary, Started,
};
use phux_server::server2::SOCKET;
use tokio_util::sync::CancellationToken;

use crate::client::{Client, rand_bytes};
use crate::goes_on::{at, review};
use crate::life::{made, session, state};
use crate::server::run;

/// It says something else each time it is asked what it would run.
#[derive(Debug, Default)]
struct Fickle {
    echo: Echo,
    asked: AtomicUsize,
}

impl Creator for Fickle {
    fn declare(&self) -> Declaration {
        self.echo.declare()
    }

    fn registered(&self, core: CreatorPort) {
        self.echo.registered(core);
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.echo.start(start, core)
    }

    fn review(&self, _: &FlavorName, _: &Opaque, _: Option<&Opaque>) -> Result<Review, Refused> {
        let greeting = format!("answer {}.", self.asked.fetch_add(1, Ordering::Relaxed));
        Ok(Review {
            options: Echo::options(&greeting),
            summary: StartSummary {
                argv: vec![greeting],
                ..StartSummary::default()
            },
            needs_owner: true,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.echo.resume(resume, core)
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        self.echo.call(call)
    }
}

fn ended(client: &mut Client, block: BlockKey) -> Result<Revision, &'static str> {
    let row = client.mirror.view().and_then(|view| view.block(block));
    let run = row.and_then(|row| row.run.as_ref()).ok_or("no run")?.id;
    client.done(&Request::stop(block, run, true));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let row = client.mirror.view().and_then(|view| view.block(block));
    Ok(row.ok_or("no block")?.revision)
}

fn look(client: &mut Client, block: BlockKey) -> Result<StreamId, String> {
    let block = at(client, block);
    let opened = client.ask(|request_id| {
        let open = ViewOpen {
            request_id,
            caller: None,
            block,
            output: "screen".to_owned(),
            formats: vec!["text/plain".to_owned()],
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
    match opened {
        Ok(ToClient::ViewOpened(opened)) => Ok(opened.stream),
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn a_yes_starts_what_was_read() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let stop = CancellationToken::new();
    let (dir, stops) = (home.path().join("two"), stop.clone());
    let within = Duration::from_secs(5);
    let server = std::thread::spawn(move || run(dir, Arc::new(Fickle::default()), stops, within));
    let ends = stop.drop_guard();

    let mut client = Client::new(&home.path().join("two").join(SOCKET));
    let work = session(&mut client, "work");
    let flavor = FlavorRef {
        creator: "toy.echo".parse()?,
        flavor: Echo::flavor(),
        from: None,
        base: None,
    };
    let mut opening = Opening::new(flavor, Echo::options("first."));
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    client.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let seen = ended(&mut client, block)?;

    let old = review(&mut client, block)?;
    let new = review(&mut client, block)?;
    assert_eq!((&*old.argv[0], &*new.argv[0]), ("answer 0.", "answer 1."));
    let stale = Request::run_reviewed(block, seen, old.options_digest);
    let id = OperationId::from_bytes(rand_bytes());
    let no = client.apply(id, &stale).err().ok_or("it was started")?;
    assert_eq!(no.refusal.map(|no| no.reason), Some("not_reviewed".into()));

    client.done(&Request::run_reviewed(block, seen, new.options_digest));
    client.until("again", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let view = look(&mut client, block)?;
    client.shows(view, "answer 1.");

    // It ran since, so what was read of it does not count any more.
    let seen = ended(&mut client, block)?;
    let id = OperationId::from_bytes(rand_bytes());
    let old = Request::run_reviewed(block, seen, new.options_digest);
    let no = client.apply(id, &old).err().ok_or("it was started")?;
    assert_eq!(no.refusal.map(|no| no.reason), Some("not_reviewed".into()));

    // A person who starts it without reading gets what it says then.
    client.done(&Request::run_again(block, seen, None));
    client.until("again", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let view = look(&mut client, block)?;
    client.shows(view, "answer 2.");
    drop((client, ends));
    server.join().map_err(|_| "the server fell over")?;
    Ok(())
}
