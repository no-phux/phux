//! What a phone hears while its app is closed: two counts, by way of a gateway.

use std::error::Error;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use phux_client::blocks::State;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{AWAY, JSON};
use serde_json::{Value, json};

use super::asked::{an_agent_asks, answers};
use super::{Paired, Phone, Tested};
use crate::server::SOON;

const SECRET: &str = "0123456789abcdef";

/// Longer than the server takes to compare what there is with what it said.
const QUIET: Duration = Duration::from_secs(11);

/// Takes what is posted, as the gateway that Apple hears it from.
struct Gateway {
    url: String,
    posts: Receiver<Value>,
}

/// The body of one post.
fn posted(stream: &mut TcpStream) -> Result<Value, Box<dyn Error>> {
    stream.set_read_timeout(Some(SOON))?;
    let mut request = String::new();
    while !request.ends_with('}') {
        let mut some = [0; 512];
        let read = stream.read(&mut some)?;
        assert_ne!(read, 0, "{request}");
        request.push_str(std::str::from_utf8(&some[..read])?);
    }
    stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n")?;
    let (head, body) = request.split_once("\r\n\r\n").ok_or("no body")?;
    assert!(head.contains(&format!("Bearer {SECRET}")), "{head}");
    Ok(serde_json::from_str(body)?)
}

impl Gateway {
    fn new() -> std::io::Result<Self> {
        let listens = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/push", listens.local_addr()?);
        let (says, posts) = channel();
        std::thread::spawn(move || {
            for mut stream in listens.incoming().flatten() {
                let Ok(body) = posted(&mut stream) else {
                    return;
                };
                if says.send(body).is_err() {
                    return;
                }
            }
        });
        Ok(Self { url, posts })
    }

    /// What the app says each time that it is there: where to post when it is not.
    fn is_for(&self, phone: &mut Phone) -> Tested {
        let to = json!({"gateway": self.url, "grant": SECRET, "host": "mini"});
        let ask = serde_json::to_vec(&json!({"device": "phone", "to": to}))?;
        let asked = phone
            .computer
            .call(wire::Target::Host, AWAY, wire::Opaque::new(JSON, ask));
        assert_eq!(phone.answered::<Value>(AWAY, asked)?, Value::Null);
        Ok(())
    }

    /// The next post says that so many wait, and no name.
    fn hears(&self, waiting: u64) -> Tested {
        // A phone that says nothing is gone after half a minute, and counts are posted every few seconds.
        let body = self.posts.recv_timeout(SOON * 3)?;
        let working = &body["working"];
        assert!(working.is_u64(), "{body}");
        let all =
            json!({"schema_version": 1, "host": "mini", "waiting": waiting, "working": working});
        assert_eq!(body, all);
        Ok(())
    }

    fn hears_nothing(&self) {
        let said = self.posts.recv_timeout(QUIET);
        assert_eq!(said, Err(RecvTimeoutError::Timeout));
    }
}

#[test]
fn a_phone_hears_counts_while_it_is_away_and_until_it_is_removed() -> Tested {
    let mut paired = Paired::new()?;
    let gateway = Gateway::new()?;
    let target = paired.target(&format!("quic://{}", paired.quic))?;
    let mut phone = Phone::new(target.clone())?;
    phone.is("it", |state| matches!(state, State::Here(_)));
    gateway.is_for(&mut phone)?;
    gateway.hears_nothing();

    // Its card shows something else from then on.
    drop(phone);
    gateway.hears(0)?;
    an_agent_asks(&paired.here)?;
    gateway.hears(1)?;
    gateway.hears_nothing();

    // It is back, and sees for itself.
    let mut phone = Phone::new(target)?;
    let session = phone.shows();
    gateway.is_for(&mut phone)?;
    let (key, asked) = phone.is_asked(session);
    let block = phone.opens_block(key)?;
    answers(&phone, block, &asked)?;
    paired.here.has("go yes\n");
    gateway.hears_nothing();

    // Nobody is told of who may not come back.
    paired.here.does(&["workload", "revoke", &paired.device])?;
    gateway.hears_nothing();
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
