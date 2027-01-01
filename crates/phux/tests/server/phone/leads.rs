//! What a phone does through its computer: decide what waits for the owner's
//! yes, start an agent, and go on to the computers that it has linked.

use phux_client::blocks::{Once, State, terminal};
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::CloseTarget;
use phux_core::resource::TerminalLaunch;
use phux_core::{Attrs, SessionLifetime};
use phux_protocol::v2::host::{APPROVALS, ApprovalsAnswer, COMPUTERS, Computer};

use super::{Paired, Phone, Tested, lets_in};
use crate::box_there::{Any, stands_in};
use crate::server::until;

/// May look and type, and has to ask before it ends something.
const ASKS_FIRST: &str = "inventory,observe,input,?signal,?terminate@global";

/// A guest closes a block, which waits until the phone says yes.
#[test]
fn the_phone_says_yes_to_what_a_guest_asks() -> Tested {
    let mut paired = Paired::new()?;
    let at = format!("quic://{}", paired.quic);
    let mut phone = Phone::new(paired.target(&at)?)?;
    let session = phone.shows();
    let (_, trust) = lets_in(&paired.here, "guest", ASKS_FIRST, &paired.pin);
    let own = std::mem::replace(&mut paired.trust, trust);
    let mut guest = Phone::new(paired.target(&at)?)?;
    paired.trust = own;
    guest.shows();
    let first = |phone: &Phone| {
        phone
            .computer
            .records(|all| Some(all.session(session)?.blocks().next()?.key))
    };
    let block = first(&guest).ok_or("no block")?;
    let close = Request::close(CloseTarget::Block(block), 0);
    let asked = guest.computer.once(Once::Change(close));

    let held = until("the question", || {
        let list: ApprovalsAnswer = phone.reads(APPROVALS).ok()?;
        list.approvals.into_iter().next()
    });
    assert_eq!(first(&phone), Some(block), "nobody said yes");
    let id = held.id;
    let yes = phone.computer.once(Once::Decide { id, approve: true });
    phone.are_done(vec![yes]);
    phone.until("it is gone", |phone| {
        (first(phone) != Some(block)).then_some(())
    });
    guest.are_done(vec![asked]);
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// The server that the phone is paired with passes it on, and holds it to
/// what it may do.
#[test]
fn a_linked_computer_is_reached_through_the_paired_one() -> Tested {
    let mut paired = Paired::new()?;
    let far = Any::start(2);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let home = paired.here.home.path();
    stands_in(home, &far.command(&[]));
    let config = home.join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config)?;
    let link = "[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n";
    std::fs::write(&config, format!("{known}\n{link}"))?;
    for (scheme, at) in [("quic", paired.quic), ("wss", paired.web)] {
        let target = paired.target(&format!("{scheme}://{at}"))?;
        let mut near = Phone::new(target.clone())?;
        near.is("the paired one", |state| matches!(state, State::Here(_)));
        let list: Vec<Computer> = near.reads(COMPUTERS)?;
        assert_eq!(list[0].name, "box");
        assert!(list[0].why.is_none(), "{list:?}");

        let mut there = Phone::new(target.clone().behind("box".to_owned()))?;
        let session = there.shows();
        let block = there.opens(session)?;
        let keys = there.types(block, scheme);
        there.are_done(keys);
        until("what was typed", || {
            far.does(&["snapshot", "@1"]).contains(scheme).then_some(())
        });
        let mut nowhere = Phone::new(target.behind("nowhere".to_owned()))?;
        let said = |state: &State| matches!(state, State::Looking { why: Some(why) } if why.contains("nowhere"));
        nowhere.is("why not", said);
    }
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// What Talk to Phux asks for: a session of its own, with the agent on the
/// words that the person said. The line is what `agent_argv` and `claude_line` of
/// the app make.
#[test]
fn the_phone_starts_an_agent_on_what_a_person_said() -> Tested {
    let mut paired = Paired::new()?;
    let home = paired.here.home.path().to_owned();
    let claude = "claude() { printf '%s in %s' \"$1\" \"$PWD\" > \"$HOME/asked\"; }\n";
    std::fs::write(home.join(".profile"), claude)?;
    let folder = home.join("tennis");
    std::fs::create_dir(&folder)?;
    // As a shell names it: a Mac's temporary folder is behind a link.
    let folder = folder.canonicalize()?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    phone.shows();
    let script = r#"exec "${SHELL:-/bin/sh}" -lic "$0""#;
    let line = r"claude 'fix it, don'\''t skip it'";
    let block = terminal(TerminalLaunch {
        argv: ["/bin/sh", "-c", script, line].map(str::to_owned).to_vec(),
        cwd: Some(folder.clone()),
        ..TerminalLaunch::default()
    });
    let tabs: Vec<_> = block.into_iter().map(OpenTab::of).collect();
    let lifetime = SessionLifetime::Persistent;
    let request = Request::create_session("tennis".to_owned(), lifetime, Attrs::default(), &tabs);
    let asked = phone.computer.once(Once::Change(request));
    phone.are_done(vec![asked]);
    let said = format!("fix it, don't skip it in {}", folder.display());
    until("the agent has the words", || {
        let read = std::fs::read_to_string(home.join("asked")).ok()?;
        (read == said).then_some(())
    });
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
