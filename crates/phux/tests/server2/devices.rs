//! Devices that are paired with a 2.0 server, over the network.

use std::error::Error;
use std::net::{TcpListener, UdpSocket};
use std::path::Path;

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
