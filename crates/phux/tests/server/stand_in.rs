//! A computer that joined a hub while 1.x had the port there, after 1.x has
//! stopped: the port it wrote down is closed.

use std::error::Error;
use std::net::{SocketAddr, UdpSocket};
use std::process::Stdio;

use crate::line::Computer;
use crate::paired;
use crate::server::until;

/// A free port, with a free one beside it.
fn two_free() -> Result<(SocketAddr, SocketAddr), Box<dyn Error>> {
    loop {
        let own = UdpSocket::bind("127.0.0.1:0")?;
        let at = own.local_addr()?;
        let beside = SocketAddr::new(at.ip(), at.port().saturating_add(2));
        if UdpSocket::bind(beside).is_ok() {
            return Ok((at, beside));
        }
    }
}

#[test]
fn a_joined_computer_finds_its_hub_after_1x_has_stopped() -> Result<(), Box<dyn Error>> {
    let (hub, far) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let (own, beside) = two_free()?;
    let (own, beside) = (own.to_string(), beside.to_string());
    let mut server = hub
        .command(&["server", "--session", "work", "--quic", &own])
        .env("PHUX_NO_AUTO_LISTEN", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    until("its port", || {
        let status = hub.phux(&["status", "--json"]).ok()?;
        let status = (status.code == Some(0)).then(|| status.json())?;
        status["remote_listeners"][0]["bound"]
            .as_bool()?
            .then_some(())
    });

    let ticket = hub.phux(&["host", "ticket", "box", "--hub", &own, "--json"])?;
    assert_eq!(ticket.code, Some(0), "{ticket:?}");
    let code = ticket.json()["join_code"]
        .as_str()
        .ok_or("no code")?
        .to_owned();
    let joined = paired::output_with_stdin(far.command(&["host", "join", "-"]), code.as_bytes());
    assert!(joined.status.success(), "{joined:?}");
    let config = far.home.path().join(".config/phux/config.toml");
    let written = std::fs::read_to_string(&config)?;
    assert!(written.contains(&own), "{written}");
    std::fs::write(&config, written.replace(&own, &beside))?;

    let mut other = far.starts(&["--session", "there"])?;
    until("the joined computer at its hub", || {
        let listed = hub.phux(&["ls", "box"]).ok()?;
        listed.out.contains("there").then_some(())
    });
    // Mail and claims go the same way, each with a dial of its own.
    let said = far.phux(&["claim", "list"])?;
    assert!(!said.err.contains("no answer"), "{said:?}");

    far.stops()?;
    hub.stops()?;
    other.wait()?;
    server.wait()?;
    Ok(())
}
