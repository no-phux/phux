//! A page of the computer, opened on the phone.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use phux_client::blocks::Tries;
use phux_client::blocks::forward::{Ports, Said};
use phux_client::ports::PortsRecord;
use phux_client_runtime::local_forward::Port;
use phux_client_runtime::reconnect::Ladder;
use phux_protocol::forward::ForwardListener;
use phux_protocol::v2 as wire;
use phux_protocol::v2::forward::LIST;
use phux_protocol::v2::terminal::{PORTS, PORTS_JSON};

use super::{Paired, Phone, Tested, lets_in};
use crate::server::{SOON, until};

/// Answers each connection with what it was asked.
fn serves_a_page() -> std::io::Result<u16> {
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let port = listens.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listens.incoming().flatten() {
            std::thread::spawn(move || {
                let mut asked = [0; 64];
                let read = stream.read(&mut asked).unwrap_or(0);
                let page = [b"page ", &asked[..read]].concat();
                drop(stream.write_all(&page));
            });
        }
    });
    Ok(port)
}

/// What a browser gets there. Nothing: it was refused.
fn loads(at: SocketAddr, path: &str) -> String {
    let mut said = String::new();
    let page = TcpStream::connect(at).and_then(|mut stream| {
        stream.set_read_timeout(Some(SOON))?;
        stream.write_all(path.as_bytes())?;
        stream.read_to_string(&mut said)
    });
    page.map_or_else(|_| String::new(), |_| said)
}

/// The first page waits for the way there, the next ones share it, and it is
/// there again after the server was away.
#[test]
fn a_page_of_the_computer_opens_on_the_phone() -> Tested {
    let paired = Paired::new()?;
    let page = serves_a_page()?;
    for (scheme, at) in [("quic", paired.quic), ("wss", paired.web)] {
        let target = paired.target(&format!("{scheme}://{at}"))?;
        let mut phone = Phone::new(target.clone())?;
        phone.shows();
        let (wakes, waits) = channel();
        let wake = Arc::new(move || wakes.send(()).unwrap_or_default());
        let ports = Ports::new(target, "phone", Tries::default(), wake)?;
        // The page itself has the number here.
        let here = ports.open(page, Port::Prefer)?;
        assert_ne!(here.port(), page);
        assert_eq!(ports.open(page, Port::Prefer)?, here, "one serves both");
        assert_eq!(loads(here, scheme), format!("page {scheme}"));

        let listed = |phone: &mut Phone| -> Vec<ForwardListener> {
            until("the list", || phone.reads(LIST).ok())
        };
        let id = until("it is listed", || Some(listed(&mut phone).first()?.id));
        ports.moved();
        until("another connection", || {
            let next = listed(&mut phone).first()?.id;
            (next != id).then_some(())
        });
        assert_eq!(loads(here, "again"), "page again");

        let nobody = ports.open(1, Port::Prefer)?;
        assert_eq!(loads(nobody, "x"), "");
        waits.recv_timeout(SOON)?;
        let said = ports.said();
        assert!(
            matches!(&said[..], [Said::Failed(why)] if why.contains("localhost:1")),
            "{said:?}"
        );
        assert!(ports.close(nobody));
        until("only one", || (listed(&mut phone).len() == 1).then_some(()));

        let id = listed(&mut phone)[0].id;
        paired.here.does(&["forward", "close", &id.to_string()])?;
        waits.recv_timeout(SOON)?;
        assert!(matches!(&ports.said()[..], [Said::Stopped(one)] if one.local == here));
        assert!(ports.list().is_empty());
        until("the port is free", || {
            TcpStream::connect(here).is_err().then_some(())
        });
    }
    paired.here.stops()?;
    let mut server = paired.server;
    server.wait()?;
    Ok(())
}

/// A phone may ask a block which ports its programs listen on.
#[test]
fn a_block_says_what_listens_in_it() -> Tested {
    let paired = Paired::new()?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    let session = phone.shows();
    let block = phone.opens(session)?.block;
    let nothing = wire::Opaque::new(PORTS_JSON, "");
    let to = wire::Target::Block(block);
    let listens: PortsRecord = phone.reads_of(to, PORTS, nothing)?;
    assert!(listens.ports.is_empty());
    paired.here.stops()?;
    let mut server = paired.server;
    server.wait()?;
    Ok(())
}

/// What was refused is tried again when somebody taps the link again, or the
/// app comes back, and says so again when it is still refused. That
/// is at once, though its own tries here are an hour apart.
#[test]
fn a_refused_port_is_tried_again() -> Tested {
    let mut paired = Paired::new()?;
    let (_, trust) = lets_in(
        &paired.here,
        "looks",
        "inventory,observe@global",
        &paired.pin,
    );
    paired.trust = trust;
    let (wakes, waits) = channel();
    let wake = Arc::new(move || wakes.send(()).unwrap_or_default());
    let target = paired.target(&format!("quic://{}", paired.quic))?;
    let hour = Duration::from_secs(3600);
    let ladder = Ladder {
        floor: hour,
        ceiling: hour,
    };
    let tries = Tries {
        ladder,
        ..Tries::default()
    };
    let ports = Ports::new(target, "phone", tries, wake)?;
    let refused = || -> Tested {
        waits.recv_timeout(SOON)?;
        let said = ports.said();
        assert!(matches!(&said[..], [Said::Failed(_)]), "{said:?}");
        Ok(())
    };
    let here = ports.open(1, Port::Prefer)?;
    refused()?;
    assert_eq!(ports.open(1, Port::Prefer)?, here);
    refused()?;
    ports.moved();
    refused()?;
    assert_eq!(ports.open(1, Port::Prefer)?, here);
    refused()?;
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
