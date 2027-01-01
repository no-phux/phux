//! Devices that are paired with the server, over the network.

use std::error::Error;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Stdio};

use phux_protocol::v2::client::Hello;
use phux_protocol::wire::frame::DetachReason;

use crate::client::Client;
use crate::line::{Computer, named};
use crate::paired;
use crate::person::configure;
use crate::phone::{Paired, doors};
use crate::server::until;

/// Add to the config: how a paired device dials this very server.
pub fn dials(config: &Path, name: &str, endpoint: &str, more: &str) -> std::io::Result<()> {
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
    let (quic, web) = doors().ok_or("no free ports")?;
    let (quic, web) = (quic.to_string(), web.to_string());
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
    // Null when somebody took the port before the server did.
    assert_eq!(pair["ws_addr"], web.as_str(), "{pair}");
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
    // Whose listener it is says who the device is, and not what it is called.
    let mut listens = here.command(&["forward", "-L", "0:localhost:1"]).spawn()?;
    let id = until("a listener", || {
        let said = here
            .phux(&["forward", "ls", "--json", "--remote", "near"])
            .ok()?;
        let id = said.json()["listeners"][0]["id"].as_u64()?;
        Some(id.to_string())
    });
    let said = here.phux(&["forward", "close", &id, "--remote", "near"])?;
    assert!(said.err.contains("only the owner"), "{said:?}");
    here.does(&["forward", "close", &id])?;
    assert!(listens.wait()?.success());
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

/// Paired devices that speak 1.x would reach the wrong server.
#[test]
fn a_1x_server_keeps_its_port_when_it_is_restarted() -> Result<(), Box<dyn Error>> {
    let here = Computer::new()?;
    configure(here.home.path(), "[policy]\nmode = \"paired\"\n")?;
    let at = doors().ok_or("no free ports")?.1.to_string();
    let old = |args: &[&str]| here.in_1x(args);
    let starts = || -> std::io::Result<Child> {
        let mut server = old(&["server", "--no-seed", "--listen", &at]);
        let child = server.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        until("a 1.x server", || UnixStream::connect(here.old()).ok());
        child
    };
    let has_port = || {
        let said = old(&["status", "--json"]).output().ok()?;
        let said: serde_json::Value = serde_json::from_slice(&said.stdout).ok()?;
        said["remote_listeners"][0]["bound"].as_bool()
    };
    std::fs::create_dir_all(here.old().parent().ok_or("no folder")?)?;
    let mut first = starts()?;
    until("its port", || has_port()?.then_some(()));
    let mut new = here.starts(&["--no-seed", "--listen", &at])?;
    for round in 0..10 {
        if round % 2 == 0 {
            assert!(old(&["upgrade"]).output()?.status.success());
        } else {
            assert!(old(&["kill", "--server"]).output()?.status.success());
            first.wait()?;
            first = starts()?;
        }
        until("its port again", || has_port()?.then_some(()));
    }
    assert!(old(&["kill", "--server"]).output()?.status.success());
    first.wait()?;
    here.stops()?;
    new.wait()?;
    Ok(())
}

/// The one of 1.x may stay for days, and began before any device was paired.
#[test]
fn a_port_that_the_1x_server_does_not_have_is_taken_at_once() -> Result<(), Box<dyn Error>> {
    let here = Computer::new()?;
    configure(here.home.path(), "[policy]\nmode = \"paired\"\n")?;
    std::fs::create_dir_all(here.old().parent().ok_or("no folder")?)?;
    let mut old = here.in_1x(&["server", "--no-seed"]).spawn()?;
    until("a 1.x server", || UnixStream::connect(here.old()).ok());
    let (_, at) = doors().ok_or("no free ports")?;
    let mut server = here.starts(&["--no-seed", "--listen", &at.to_string()])?;
    until("its port", || TcpStream::connect(at).ok());
    here.does(&["upgrade", "--json"])?;
    until("its port again", || TcpStream::connect(at).ok());
    here.stops()?;
    server.wait()?;
    let mut stop = here.command(&["server", "stop", "--yes"]);
    assert!(
        stop.env("PHUX_SOCKET", here.old())
            .output()?
            .status
            .success()
    );
    old.wait()?;
    Ok(())
}

/// The programs in the old one may live for days. Until then a device that is
/// paired reaches the new one two ports further, and only it.
#[test]
fn a_paired_device_reaches_2_0_beside_a_1x_server() -> Result<(), Box<dyn Error>> {
    let here = Computer::new()?;
    let home = here.home.path();
    let config = home.join(".config/phux/config.toml");
    paired::write_paired_policy(&config);
    let enrolled = paired::enroll_client(home, |args, stdin| {
        paired::output_with_stdin(here.command(args), stdin)
    });
    let (quic, web) = doors().ok_or("no free ports")?;
    let (quic_at, web_at) = (quic.to_string(), web.to_string());
    let ports = ["--quic", &quic_at, "--listen", &web_at];
    std::fs::create_dir_all(here.old().parent().ok_or("no folder")?)?;
    let mut old = here.in_1x(&[&["server", "--session", "old"], &ports[..]].concat());
    old.env("PHUX_WS_SECURE", "1");
    let mut old = old.spawn()?;
    until("the ports of 1.x", || {
        let mut status = here.command(&["status"]);
        let said = status.env("PHUX_SOCKET", here.old()).output().ok()?;
        let said = String::from_utf8(said.stdout).ok()?;
        (said.contains(&format!("quic {quic_at}")) && said.contains(&format!("wss {web_at}")))
            .then_some(())
    });
    let mut new = here.command(&[&["server", "--session", "work"], &ports[..]].concat());
    let mut new = new.env("PHUX_WS_SECURE", "1").spawn()?;
    let beside = |at: SocketAddr| SocketAddr::new(at.ip(), at.port() + 2);
    for (kind, at) in [("quic", quic), ("wss", web)] {
        let open = format!(
            "{kind} {} for {at} while that port is kept for phux 1.x",
            beside(at)
        );
        until(&open, || {
            here.phux(&["status"])
                .ok()?
                .out
                .contains(&open)
                .then_some(())
        });
    }
    // The new one began with the sessions of the old.
    let made = here.phux(&["new", "--json", "-s", "work", "--", "/bin/cat"])?;
    assert_eq!(made.code, Some(0), "{made:?}");
    let doctor = here.phux(&["doctor"])?;
    assert!(
        doctor.out.contains("while that port is kept for phux 1.x"),
        "{doctor:?}"
    );

    // What pairs a new device names the port that stays.
    let pair = here.phux(&["pair", "--json"])?.json();
    assert_eq!(pair["quic_addr"], quic_at.as_str(), "{pair}");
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
    dials(&config, "near", &format!("quic://{}", beside(quic)), &more)?;
    dials(&config, "web", &format!("wss://{}", beside(web)), &more)?;
    for way in ["near", "web"] {
        let said = here.phux(&["ls", "--json", "--remote", way])?;
        assert_eq!(said.code, Some(0), "{way}: {said:?}");
        assert!(named(&said.json(), "work"), "{way}: {said:?}");
    }
    // A server that has it linked under the port that stays finds it too.
    let known = std::fs::read_to_string(&config)?;
    let finds_it = || -> Result<(), Box<dyn Error>> {
        for at in [format!("quic://{quic}"), format!("wss://{web}")] {
            let linked = format!("[[satellites]]\nname = \"linked\"\nendpoint = \"{at}\"\n{more}");
            std::fs::write(&config, format!("{known}\n{linked}"))?;
            let said = here.phux(&["ls", "linked"])?;
            assert!(said.out.contains("work"), "{at}: {said:?}");
            let all = here.phux(&["ls", "--all"])?;
            assert!(all.out.contains("linked"), "{at}: {all:?}");
            assert!(!all.out.contains("can't be listed"), "{at}: {all:?}");
        }
        Ok(())
    };
    finds_it()?;
    let mut stop = here.command(&["server", "stop", "--yes"]);
    assert!(
        stop.env("PHUX_SOCKET", here.old())
            .output()?
            .status
            .success()
    );
    old.wait()?;
    // And while nobody has that one.
    finds_it()?;
    let status = here.phux(&["status"])?.out;
    assert!(
        status.contains("while that port is kept for phux 1.x"),
        "{status}"
    );
    here.stops()?;
    new.wait()?;
    Ok(())
}

/// It is told why, and nobody looks for another server there.
#[test]
fn a_linked_computer_says_that_it_took_the_key_back() -> Result<(), Box<dyn Error>> {
    let mut paired = Paired::new()?;
    let beside = UdpSocket::bind(("127.0.0.1", paired.quic.port() + 2))?;
    beside.set_nonblocking(true)?;
    let here = &paired.here;
    let config = here.home.path().join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config)?;
    let (at, trust) = (paired.quic, &paired.trust);
    let linked = format!("[[satellites]]\nname = \"linked\"\nendpoint = \"quic://{at}\"\n{trust}");
    std::fs::write(&config, format!("{known}\n{linked}"))?;
    let said = here.phux(&["ls", "linked"])?;
    assert!(said.out.contains("work"), "{said:?}");
    here.does(&["workload", "revoke", &paired.device])?;
    let said = here.phux(&["ls", "linked"])?;
    assert!(said.err.contains("take this computer's key"), "{said:?}");
    let looked = beside.recv(&mut [0; 1]).map_err(|why| why.kind());
    assert_eq!(looked, Err(std::io::ErrorKind::WouldBlock));
    here.stops()?;
    paired.server.wait()?;
    Ok(())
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
    let quic = doors().ok_or("no free ports")?.0.to_string();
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

/// A code is good for one computer, once, until it is taken back.
#[test]
fn who_joined_is_out_when_it_is_removed() -> Result<(), Box<dyn Error>> {
    let (here, there) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
    here.does(&["workload", "authority", "--init"])?;
    let quic = doors().ok_or("no free ports")?.0.to_string();
    let mut servers = [
        serves(&here, &["--session", "ours", "--quic", &quic])?,
        serves(&there, &["--session", "work"])?,
    ];
    let ticket = || {
        let ticket = here.phux(&["host", "ticket", "box", "--hub", &quic, "--json"])?;
        Ok::<_, Box<dyn Error>>(ticket.json())
    };
    let joins = |ticket: &serde_json::Value| {
        let code = ticket["join_code"].as_str().ok_or("no code")?;
        Ok::<_, Box<dyn Error>>(there.phux(&["host", "join", code, "--json"])?.code)
    };
    let taken_back = ticket()?;
    let id = taken_back["ticket_id"].as_str().ok_or("no id")?;
    here.does(&["workload", "revoke", id, "--json"])?;
    assert_ne!(joins(&taken_back)?, Some(0));
    let good = ticket()?;
    assert_eq!(joins(&good)?, Some(0));
    assert_ne!(joins(&good)?, Some(0), "it was used");
    until("the link", || {
        (here.phux(&["ls", "box"]).ok()?.code == Some(0)).then_some(())
    });

    let mut client = Client::through(&here.socket(), "box", Hello::new("a test"));
    let removed = here.phux(&["host", "rm", "box", "--json"])?.json();
    assert_eq!(removed["revoked_credentials"], 1, "{removed}");
    assert!(client.is_over());
    assert_ne!(here.phux(&["ls", "box"])?.code, Some(0));
    for one in [&there, &here] {
        one.stops()?;
    }
    for server in &mut servers {
        server.wait()?;
    }
    Ok(())
}
