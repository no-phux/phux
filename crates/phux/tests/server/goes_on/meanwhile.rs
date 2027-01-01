//! What a person does while a server that just started looks at what ended.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, OnEnd, RunState};

use super::{Home, Tested, revision};
use crate::client::{Client, rand_bytes};
use crate::life::{command, made, session, shell, state};

/// An agent that is told that its terminal is gone may take a while to end.
#[test]
fn what_is_slow_to_end_goes_on_once_it_has() -> Tested {
    let mut home = Home::new("")?;
    let agent = home.home.path().join("plugin/agent.sh");
    fs::write(
        &agent,
        "echo \"agent $*\" >> ran\ntrap 'sleep 1; exit' HUP\nwhile :; do sleep 0.1; done\n",
    )?;
    let agent = agent.to_str().ok_or("no text")?;
    let made = home.phux(&["new", "--json", "-s", "work", "--", "/bin/sh", agent]);
    let at = format!("@{}", made.json()["terminal_id"]);
    home.ran(&["agent"]);
    let open = ["agent", "session", "open", "--provider", "acme"];
    let opened = home.phux(&[&open[..], &["--native-id", "one", &at]].concat());
    assert_eq!(opened.code, Some(0), "{opened:?}");
    home.again(libc::SIGKILL)?;
    home.ran(&["agent", "agent --resume one"]);
    Ok(())
}

/// Clients come in while the server looks at what ended. What they start then
/// may be over before its turn comes, and is not to run once more.
#[test]
fn what_a_person_starts_meanwhile_runs_once() -> Tested {
    let place = tempfile::tempdir()?;
    let program = place.path().join("one");
    fs::write(
        &program,
        "#!/bin/sh\necho ran >> ran\n[ -e over ] && exit 0\nexec sleep 600\n",
    )?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    let path = program.display().to_string();
    let mut home = Home::new(&format!("[defaults]\nshell = {path:?}\n"))?;
    let mut client = Client::new(&home.socket());
    let work = session(&mut client, "work");
    let mut keeps = |mut opening: Opening| {
        opening.block.on_end = OnEnd::Keep;
        made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))))
    };
    let others = [(); 40].map(|()| keeps(command(&["/usr/bin/true"])));
    let block = keeps(shell());
    let is = |client: &Client, block, wanted| state(client, block) == Some(wanted);
    client.until("all of it is on record", |client| {
        let mut others = others.iter();
        is(client, block, RunState::Running) && others.all(|one| is(client, *one, RunState::Ended))
    });
    home.ran(&["ran"]);
    let run = |client: &Client| Some(client.mirror.view()?.block(block)?.run.as_ref()?.id);
    let first = run(&client);
    fs::write(home.home.path().join("over"), "")?;
    home.again(libc::SIGKILL)?;

    let mut client = Client::new(&home.socket());
    client.watch(work);
    let seen = revision(&client, block).ok_or("no block")?;
    // Unless the server was first. Only one of them starts it.
    if run(&client) == first {
        let operation = OperationId::from_bytes(rand_bytes());
        drop(client.apply(operation, &Request::run_again(block, seen, None)));
    }
    client.until("the server has looked at all of them", |client| {
        let has_title = |block: &BlockKey| {
            let live = client.mirror.view()?.live_of(*block)?;
            live.status.as_ref()?.title.as_ref().map(|_| ())
        };
        let mut others = others.iter();
        run(client) != first
            && is(client, block, RunState::Ended)
            && others.all(|one| has_title(one).is_some())
    });
    home.ran(&["ran", "ran"]);
    Ok(())
}
