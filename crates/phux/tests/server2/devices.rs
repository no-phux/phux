//! Devices that are paired with a 2.0 server, over the network.

use std::error::Error;
use std::net::{TcpListener, UdpSocket};
use std::path::Path;
use std::process::Child;

use phux_protocol::v2::client::Hello;
use phux_protocol::wire::frame::DetachReason;

use crate::client::Client;
use crate::line::{Computer, named};
use crate::paired;
use crate::server::until;

/// Add to the config: how a paired device dials this very server.
fn dials(config: &Path, name: &str, endpoint: &str, more: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(config)?;
    let entry = format!("{text}\n[[remote]]\nname = \"{name}\"\nendpoint = \"{endpoint}\"\n{more}");
    std::fs::write(config, entry)
}

/// It works over QUIC and over WebSocket, and still does after an upgrade.
#[test]
fn a_paired_device_does_what_the_owner_does_here() -> Result<(), Box<dyn Error>> {
    let here = Computer::new()?;
    let home = here.home.path();
    let config = home.join(".config/phux/config.toml");
    paired::write_paired_policy(&config);
    let enrolled = paired::enroll_client(home, |args, stdin| {
        paired::output_with_stdin(here.command(args), stdin)
    });
    let quic = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let web = TcpListener::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let args = [
        "server",
        "--session",
        "work",
        "--quic",
        &quic,
        "--listen",
        &web,
    ];
    let mut server = here.command(&args).env("PHUX_WS_SECURE", "1").spawn()?;

    let pair = until("a door to pair with", || {
        let said = here.phux(&["pair", "--json"]).ok()?;
        (said.code == Some(0)).then(|| said.json())
    });
    assert_eq!(pair["quic_addr"], quic.as_str(), "{pair}");
    let text = |key: &str| {
        pair[key]
            .as_str()
            .ok_or_else(|| format!("no {key}: {pair}"))
    };
    let token = home.join("token");
    std::fs::write(&token, text("token")?)?;
    let more = format!(
        "token-file = \"{}\"\ncert-fingerprint = \"{}\"\n{}",
        token.display(),
        text("cert_fingerprint")?,
        enrolled.remote_lines()
    );
    dials(&config, "near", &format!("quic://{quic}"), &more)?;
    dials(&config, "web", &format!("wss://{web}"), &more)?;

    let lists = |way: &str| {
        let said = here.phux(&["ls", "--json", "--remote", way]);
        let said = said.ok().filter(|said| said.code == Some(0))?;
        named(&said.json(), "work").then_some(())
    };
    for way in ["near", "web"] {
        let said = here.phux(&["ls", "--json", "--remote", way])?;
        assert_eq!(said.code, Some(0), "{way}: {said:?}");
        lists(way).ok_or("the session is not listed")?;
    }
    let said = here.phux(&["run", "near/@1", "echo", "from-afar"])?;
    assert!(said.out.contains("from-afar"), "{said:?}");
    let doctor = here.phux(&["doctor", "--json"])?;
    assert!(doctor.out.contains(&quic), "{doctor:?}");

    here.does(&["upgrade", "--json"])?;
    for way in ["near", "web"] {
        until("the doors again", || lists(way));
    }
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// Start a server and wait until it answers.
fn serves(here: &Computer, args: &[&str]) -> std::io::Result<Child> {
    let child = here.command(&[&["server"], args].concat()).spawn()?;
    until("a server", || {
        let said = here.phux(&["ls"]).ok()?;
        (said.code == Some(0)).then_some(())
    });
    Ok(child)
}

/// So it is when a 1.x server still has the port.
#[test]
fn status_says_where_nobody_comes_in_yet() -> Result<(), Box<dyn Error>> {
    let here = Computer::new()?;
    paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
    let taken = UdpSocket::bind("127.0.0.1:0")?;
    let quic = taken.local_addr()?.to_string();
    let mut server = serves(&here, &["--quic", &quic])?;
    until("why it waits", || {
        let said = here.phux(&["status"]).ok()?.out;
        said.contains(&format!("quic {quic} waiting to bind"))
            .then_some(())
    });
    let status = here.phux(&["status", "--json"])?.json();
    let row = &status["remote_listeners"][0];
    assert_eq!((&row["addr"], &row["bound"]), (&quic.into(), &false.into()));
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// Nobody can dial it, so it opens the link and keeps it open.
#[test]
fn a_computer_that_connects_by_itself_is_reached() -> Result<(), Box<dyn Error>> {
    let (here, there) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
    here.does(&["workload", "authority", "--init"])?;
    let quic = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let mut servers = [
        serves(&here, &["--session", "ours", "--quic", &quic])?,
        serves(&there, &["--session", "work"])?,
    ];
    let ticket = here.phux(&["host", "ticket", "box", "--hub", &quic, "--json"])?;
    let ticket = ticket.json();
    let code = ticket["join_code"].as_str().ok_or("no code")?;
    there.does(&["host", "join", code, "--json"])?;

    let lists = || {
        let said = here.phux(&["ls", "--json", "box"]).ok()?;
        named(&said.json(), "work").then_some(())
    };
    let reached = || (here.phux(&["ls", "box"]).ok()?.code == Some(0)).then(lists)?;
    until("the link", reached);
    let said = here.phux(&["run", "box/@1", "echo", "from-behind"])?;
    assert!(said.out.contains("from-behind"), "{said:?}");
    // Both open it again, whichever of them goes on in a new process.
    for one in [&here, &there] {
        one.does(&["upgrade", "--json"])?;
        until("the link again", reached);
    }
    here.does(&["host", "disable", "box", "--json"])?;
    assert_ne!(here.phux(&["ls", "box"])?.code, Some(0));
    here.does(&["host", "enable", "box", "--json"])?;
    until("the link after a pause", reached);

    // Whoever is there hears why it ends, and does not only lose the way.
    let mut client = Client::through(&here.socket(), "box", Hello::new("a test"));
    there.stops()?;
    assert_eq!(client.last_words(), DetachReason::ServerShutdown.describe());
    here.stops()?;
    for server in &mut servers {
        server.wait()?;
    }
    Ok(())
}
