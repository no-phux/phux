//! What a session shows, before the phone goes there.

use phux_client::blocks::Records;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::resource::TerminalLaunch;
use phux_core::screen::ScreenState;
use phux_core::{Attrs, SessionLifetime};
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};

use super::{Paired, Phone, Tested, same, wire};
use crate::server::until;

#[test]
fn another_session_is_seen_without_going_there() -> Tested {
    let paired = Paired::new()?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    let here = phone.shows();
    let launch = TerminalLaunch {
        argv: ["sh", "-c", "echo seen; exec sleep 600"]
            .map(Into::into)
            .into(),
        ..TerminalLaunch::default()
    };
    let tab = OpenTab::of(phux_client::blocks::terminal(launch)?);
    let (stays, attrs) = (SessionLifetime::Persistent, Attrs::default());
    let made = phone.changes(Request::create_session(
        "deploy".to_owned(),
        stays,
        attrs,
        &[tab],
    ));
    let other = same(&made.session.ok_or("no session")?)?;
    phone.computer.peek(Some(other));
    let block = phone.until("its records", |phone| {
        phone.computer.records(|records| {
            assert!(records.session(here).is_some(), "that on the screen stays");
            Some(records.session(other)?.blocks().next()?.key)
        })
    });
    let block = wire::BlockRef {
        host: phone.opens(here)?.block.host,
        block: same(&block)?,
    };
    let ask = ScreenAsked {
        cells: true,
        ..ScreenAsked::default()
    };
    let ask = serde_json::to_vec(&ask)?;
    until("what it wrote", || {
        let ask = wire::Opaque::new(SCREEN_JSON, ask.clone());
        let to = wire::Target::Block(block);
        let screen: ScreenState = phone.reads_of(to, GET_SCREEN, ask).ok()?;
        assert!(screen.cells.is_some());
        (screen.lines.first()? == "seen").then_some(())
    });
    phone.computer.peek(None);
    until("only the one on the screen", || {
        let is_gone = |records: &Records| records.session(other).is_none();
        phone.computer.records(is_gone).then_some(())
    });
    paired.here.stops()?;
    let mut server = paired.server;
    server.wait()?;
    Ok(())
}
