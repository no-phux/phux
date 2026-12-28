//! A server is replaced while it is in use: what was said and closed
//! meanwhile, and who hinders it.

use std::collections::VecDeque;
use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, CloseTarget, OnEnd, RunState};
use phux_protocol::v2 as wire;
use rustix::process::{Pid, Signal, kill_process};

use crate::cli::{phux, with};
use crate::client::{Client, same};
use crate::life::{command, made, number, session, sh, state};
use crate::server::{Server, runs, until};

type Tested = Result<(), Box<dyn Error>>;

fn upgrade(server: &Server) {
    phux(server, &["upgrade"]).ok();
}

/// Those who ask at once, and the sessions that each has open.
const CLIENTS: u32 = 6;
const OPEN: usize = 4;

/// What a client was told is there, and what it was told is gone.
#[derive(Default)]
struct Told {
    open: VecDeque<String>,
    gone: Vec<String>,
}

/// What was asked just when the server went may be done or not, and is told so.
fn told(server: &Server, args: &[&str]) -> Option<String> {
    let said = phux(server, args);
    if said.err.contains("the server ended the connection") {
        return None;
    }
    said.ok();
    Some(said.out.trim().to_owned())
}

/// Opens sessions and closes its oldest, which has to be there.
fn asks(server: &Server, client: u32, done: &AtomicBool, count: &AtomicU32) -> Told {
    let mut all = Told::default();
    for n in 0.. {
        if done.load(Relaxed) {
            break;
        }
        let name = format!("busy-{client}-{n}");
        let Some(made) = told(server, &["new", "--json", "-s", &name, "--", "cat"]) else {
            continue;
        };
        let made: serde_json::Value = serde_json::from_str(&made).unwrap();
        let at = format!("@{}", made["terminal_id"]);
        if told(server, &["tag", "add", &at, "kept"]).is_none() {
            continue;
        }
        all.open.push_back(at);
        count.fetch_add(1, Relaxed);
        if all.open.len() > OPEN
            && let Some(oldest) = all.open.pop_front()
            && told(server, &["kill", "--yes", &oldest]).is_some()
        {
            all.gone.push(oldest);
        }
    }
    all
}

/// Says that it is over also when something fails: they would ask forever.
struct End<'a>(&'a AtomicBool);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

#[test]
fn what_was_confirmed_meanwhile_is_there() -> Tested {
    let server = Server::new();
    let (done, count) = (AtomicBool::new(false), AtomicU32::new(0));
    let all: Vec<Told> = std::thread::scope(|scope| {
        let ask = |client| {
            let (server, done, count) = (&server, &done, &count);
            scope.spawn(move || asks(server, client, done, count))
        };
        let clients: Vec<_> = (0..CLIENTS).map(ask).collect();
        let end = End(&done);
        for _ in 0..4 {
            let before = count.load(Relaxed);
            until("each asks again", || {
                (count.load(Relaxed) > before + CLIENTS).then_some(())
            });
            upgrade(&server);
        }
        drop(end);
        let all = clients.into_iter().map(|client| client.join().unwrap());
        all.collect()
    });
    let listed = phux(&server, &["ls", "--json"]).json();
    let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
    let find = |at: &String| blocks.iter().find(|block| block["at"] == at.as_str());
    let tagged = phux(&server, &["tag", "ls", "--json", "#kept"]).json();
    let tagged = tagged["terminals"].as_array().ok_or("no list")?;
    for at in all.iter().flat_map(|told| &told.open) {
        let block = find(at).ok_or_else(|| format!("{at} is gone"))?;
        assert_eq!(block["state"], "running", "{block}");
        let mut tagged = tagged.iter();
        assert!(tagged.any(|row| row["terminal"] == at.as_str()), "{at}");
    }
    let mut gone = all.iter().flat_map(|told| &told.gone);
    assert_eq!(gone.find(|at| find(at).is_some()), None, "it was closed");
    Ok(())
}

/// One who is shown a block that never stops writing, and reads nothing of it.
#[test]
fn who_stops_reading_does_not_hold_it_up() {
    let server = Server::new();
    let at = with(&server, "loud", &["sh", "-c", "exec yes"]);
    let listed = phux(&server, &["ls", "--json"]).json();
    let block = listed["blocks"][0]["id"].as_str().unwrap().parse().unwrap();
    let mut client = Client::new(&server.socket());
    client.open_view(block, Some((80, 24)));
    for _ in 0..2 {
        upgrade(&server);
        phux(&server, &["snapshot", &at]).ok();
    }
}

/// Programs that come and go do not keep it from being replaced.
#[test]
fn programs_that_end_all_the_time_do_not_hold_it_up() {
    let server = Server::new();
    let stays = with(&server, "stays", &["cat"]);
    for _ in 0..3 {
        for n in 1..=12 {
            let nap = format!("sleep 0.{:02}", n * 5);
            phux(
                &server,
                &["spawn", "--session", "stays", "--", "sh", "-c", &nap],
            )
            .ok();
        }
        upgrade(&server);
        phux(&server, &["snapshot", &stays]).ok();
    }
    until("only it is left", || {
        let listed = phux(&server, &["ls", "-q", "stays"]).out;
        (listed.trim() == stays).then_some(())
    });
}

/// An end that may be the system's is told a second later. The program is gone
/// by then, and what it showed comes along.
#[test]
fn a_program_that_was_just_ended_does_not_hold_it_up() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    let mut program = command(&["/bin/sh", "-c", "echo pid-$$.; exec sleep 600"]);
    program.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(key, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    let pid = number(&mut client, view, "pid-");
    kill_process(
        Pid::from_raw(pid.try_into()?).ok_or("no pid")?,
        Signal::TERM,
    )?;
    until("it is gone", || (!runs(pid)).then_some(()));
    upgrade(&server);
    let mut client = Client::new(&server.socket());
    client.watch(key);
    client.until("its end is told", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, &format!("pid-{pid}."));
    Ok(())
}

/// The closes and tabs of `view` that are not about `block`.
fn without(
    block: BlockKey,
    view: &wire::SessionView,
) -> (Vec<&wire::PendingClose>, Vec<&wire::Tab>) {
    let block: wire::BlockKey = same(&block);
    let closes = view.closes.iter();
    let tabs = view.tabs.iter();
    (
        closes
            .filter(|close| close.target != wire::CloseTarget::Block(block))
            .collect(),
        tabs.filter(
            |tab| !matches!(&tab.layout, wire::LayoutNode::Leaf(stack) if stack.holds(block)),
        )
        .collect(),
    )
}

/// What was closed ends with its time and not before, and until then an undo
/// brings it back to where it was.
#[test]
fn a_close_keeps_its_time_and_its_undo() {
    const TIME: Duration = Duration::from_secs(6);
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    let mut open = || made(&client.done(&Request::open_tab(key, None, &OpenTab::of(sh()))));
    let (ends, comes_back, _stays) = (open(), open(), open());
    let mut pid = |block| {
        let view = client.open_view(block, Some((80, 24)));
        client.type_in(view, "echo pid''-$$.\n");
        number(&mut client, view, "pid-")
    };
    let (its, others) = (pid(ends), pid(comes_back));

    let closed = Instant::now();
    let ms = u32::try_from(TIME.as_millis()).unwrap();
    client.done(&Request::close(CloseTarget::Block(ends), ms));
    let one = client.session_view();
    client.done(&Request::close(CloseTarget::Block(comes_back), 600_000));
    let both = client.session_view();
    assert_eq!((one.closes.len(), both.closes.len()), (1, 2));
    drop(client);

    upgrade(&server);
    let mut client = Client::new(&server.socket());
    client.watch(key);
    let kept = client.session_view();
    // Its time may run out while a busy machine replaces the server.
    if closed.elapsed() < TIME {
        assert_eq!((&kept.closes, &kept.tabs), (&both.closes, &both.tabs));
    }
    assert_eq!(without(ends, &kept), without(ends, &both));
    phux(&server, &["reopen"]).ok();
    let back = client.session_view();
    assert_eq!(without(ends, &back), without(ends, &one));
    // Asking takes time too.
    assert!(runs(its) || closed.elapsed() >= TIME);
    until("it ends", || (!runs(its)).then_some(()));
    assert!(closed.elapsed() >= TIME, "{:?}", closed.elapsed());
    assert!(runs(others));
}

/// The time of a close may run out at any moment of it.
#[test]
fn a_close_that_runs_out_meanwhile_hinders_nothing() {
    let server = Server::new();
    let stays = with(&server, "stays", &["cat"]);
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    client.done(&Request::open_tab(key, None, &OpenTab::of(sh())));
    for ms in [1, 20, 60, 150, 300] {
        let mut client = Client::new(&server.socket());
        let goes = made(&client.done(&Request::open_tab(key, None, &OpenTab::of(sh()))));
        client.done(&Request::close(CloseTarget::Block(goes), ms));
        upgrade(&server);
        until("it is gone", || {
            let mut client = Client::new(&server.socket());
            client.watch(key);
            client.mirror.view()?.block(goes).is_none().then_some(())
        });
        phux(&server, &["snapshot", &stays]).ok();
    }
}
