//! What a client asks the server for when it forwards ports, and what it is told.

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixListener;

use bytes::Bytes;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_protocol::forward::{ForwardListener, ForwardSpec};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::BlockRead;
use phux_protocol::v2::forward::{
    ANNOUNCE, AT_ONCE, BYTES, CLOSE, LIST, LISTEN, MOST_BYTES, MOST_OPEN, NEXT, Named, News, OPEN,
    Piece, READ, STOP, WRITE, read_came, sent_bytes,
};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::wire::frame::ErrorCode;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cli::phux;
use crate::client::{Client, rand_bytes};
use crate::life::{command, made, session};
use crate::person::configure;
use crate::read::read;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn std::error::Error>>;

fn call(client: &mut Client, method: &str, args: wire::Opaque) -> Result<Bytes, Failed> {
    let operation = OperationId::from_bytes(rand_bytes());
    match client.call(wire::Target::Host, method, args, operation, false)? {
        ToClient::BlockResult(answer) => Ok(answer.result.bytes),
        other => panic!("{other:?}"),
    }
}

fn does<T: DeserializeOwned>(client: &mut Client, method: &str, args: &Value) -> Result<T, Failed> {
    let said = call(client, method, wire::Opaque::new(JSON, args.to_string()))?;
    Ok(serde_json::from_slice(&said).unwrap())
}

fn opens(client: &mut Client, port: u16) -> Result<u64, Failed> {
    let to = json!({"tcp": {"host": "localhost", "port": port}});
    does(client, OPEN, &to)
}

fn sends(client: &mut Client, id: u64, at: u64, text: &'static [u8]) -> Result<Bytes, Failed> {
    let piece = Piece {
        at,
        is_last: false,
        bytes: Bytes::from_static(text),
    };
    call(
        client,
        WRITE,
        wire::Opaque::new(BYTES, sent_bytes(id, &piece)),
    )
}

fn listed(client: &mut Client) -> Vec<ForwardListener> {
    let said = read(client, LIST, &json!({})).unwrap();
    serde_json::from_slice(&said.bytes).unwrap()
}

fn news(client: &mut Client) -> Option<News> {
    let said = read(client, NEXT, &json!({})).unwrap();
    serde_json::from_slice(&said.bytes).unwrap()
}

fn spec() -> Value {
    json!(ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port: 0,
        host: "localhost".to_owned(),
        port: 80,
    })
}

/// Only this computer's own ports, and what its config lists besides. Who only
/// looks gets none.
#[test]
fn only_what_the_config_lists_is_reached_and_by_who_may_type() -> Tested {
    let home = tempfile::tempdir()?;
    let app = home.path().join("app.sock");
    let sockets = UnixListener::bind(&app)?;
    let app = app.to_str().ok_or("no path")?;
    configure(home.path(), &format!("[forward]\nallow = [\"{app}\"]\n"))?;
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    for to in [
        json!({"tcp": {"host": "192.0.2.1", "port": 80}}),
        json!({"tcp": {"host": "0.0.0.0", "port": 80}}),
        json!({"unix": "/run/other.sock"}),
    ] {
        let no = does::<u64>(&mut client, OPEN, &to).unwrap_err();
        assert!(no.message.contains("[forward] allow"), "{}", no.message);
    }
    does::<u64>(&mut client, OPEN, &json!({ "unix": app })).map_err(|no| no.message)?;
    sockets.accept()?;
    let mut outside = spec();
    outside["listen_host"] = json!("0.0.0.0");
    let no = does::<Value>(&mut client, LISTEN, &outside).unwrap_err();
    assert!(no.message.contains("only loopback"), "{}", no.message);

    let mut looker = Client::that_looks(&server.socket());
    for (method, args) in [
        (OPEN, json!({ "unix": app })),
        (LISTEN, spec()),
        (ANNOUNCE, spec()),
    ] {
        let no = does::<Value>(&mut looker, method, &args).unwrap_err();
        assert_eq!(no.code, ErrorCode::PermissionDenied, "{method}");
    }
    let no = read(&mut looker, NEXT, &json!({})).unwrap_err();
    assert_eq!(no.code, ErrorCode::PermissionDenied);
    Ok(())
}

#[test]
fn nothing_is_forwarded_where_the_config_says_so() {
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), "[forward]\ntcp = false\n").unwrap();
    let server = Server::at(home);
    let said = phux(&server, &["forward", "-L", "0:localhost:80"]);
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("[forward] tcp = false"), "{said:?}");
}

/// A connection is its client's alone. Bytes that are not next end it, and all
/// ends with the client.
#[test]
fn a_connection_belongs_to_its_client_and_loses_no_byte() -> Tested {
    let server = Server::new();
    let port = TcpListener::bind("127.0.0.1:0")?;
    let at = port.local_addr()?.port();
    let mut client = Client::new(&server.socket());
    let mut other = Client::new(&server.socket());
    let id = opens(&mut client, at).map_err(|no| no.message)?;
    let (mut there, _) = port.accept()?;
    assert!(sends(&mut other, id, 0, b"mine").is_err());
    does::<()>(&mut other, CLOSE, &json!(Named { id })).map_err(|no| no.message)?;
    sends(&mut client, id, 0, b"one").map_err(|no| no.message)?;
    sends(&mut client, id, 3, b"two").map_err(|no| no.message)?;
    let no = sends(&mut client, id, 3, b"two").unwrap_err();
    assert!(no.message.contains("out of order"), "{}", no.message);
    let mut heard = String::new();
    there.read_to_string(&mut heard)?;
    assert_eq!(heard, "onetwo");

    let mut open = Vec::new();
    for _ in 0..MOST_OPEN {
        opens(&mut client, at).map_err(|no| no.message)?;
        open.push(port.accept()?.0);
    }
    let no = opens(&mut client, at).unwrap_err();
    assert!(no.message.contains("close one"), "{}", no.message);
    drop(client);
    for mut one in open {
        assert_eq!(one.read(&mut [0; 1])?, 0);
    }
    Ok(())
}

#[test]
fn whoever_listens_hears_of_connections_and_that_another_ended_it() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let mut other = Client::new(&server.socket());
    let here: ForwardListener = does(&mut client, LISTEN, &spec()).map_err(|no| no.message)?;
    let mut came = TcpStream::connect(("127.0.0.1", here.spec.listen_port))?;
    let Some(News::Accepted { listener, id }) = news(&mut client) else {
        return Err("no news of a connection".into());
    };
    assert_eq!(listener, here.id);
    sends(&mut client, id, 0, b"hello").map_err(|no| no.message)?;
    let mut heard = [0; 5];
    came.read_exact(&mut heard)?;
    assert_eq!(&heard, b"hello");
    let told: ForwardListener = does(&mut other, ANNOUNCE, &spec()).map_err(|no| no.message)?;
    let all = listed(&mut other);
    assert_eq!(
        all.iter().map(|one| one.id).collect::<Vec<_>>(),
        [here.id, told.id]
    );
    assert_eq!(all[0].traffic.map(|traffic| traffic.active), Some(1));

    does::<()>(&mut other, STOP, &json!(Named { id: here.id })).map_err(|no| no.message)?;
    assert_eq!(news(&mut client), Some(News::Stopped { listener: here.id }));
    // What is connected goes on.
    sends(&mut client, id, 5, b"again").map_err(|no| no.message)?;
    came.read_exact(&mut heard)?;
    assert_eq!(&heard, b"again");
    drop(other);
    until("it has left", || {
        listed(&mut client).is_empty().then_some(())
    });
    Ok(())
}

/// More pieces are asked for than a client may have calls, and all of them
/// come. Keys and the screen go on.
#[test]
fn who_copies_much_still_types() -> Tested {
    const MANY: usize = 12;
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let block = made(&client.done(&Request::open_tab(
        session,
        None,
        &OpenTab::of(command(&["/bin/cat"])),
    )));
    let view = client.open_view(block, Some((80, 24)));
    let port = TcpListener::bind("127.0.0.1:0")?;
    let at = port.local_addr()?.port();
    let mut open = Vec::new();
    for _ in 0..MANY {
        open.push(opens(&mut client, at).map_err(|no| no.message)?);
        let (mut there, _) = port.accept()?;
        std::thread::spawn(move || while there.write_all(&vec![7; MOST_BYTES]).is_ok() {});
    }
    let mut waits = BTreeSet::new();
    for _ in 0..AT_ONCE {
        for id in &open {
            let request_id = 10_000 + u32::try_from(waits.len())?;
            waits.insert(request_id);
            client.send(BlockRead {
                request_id,
                caller: None,
                to: Box::new(wire::Target::Host),
                method: READ.to_owned(),
                args: wire::Opaque::new(JSON, json!(Named { id: *id }).to_string()),
                asked_by: None,
            });
        }
    }
    client.type_in(view, "typed\r");
    while !waits.is_empty() {
        match client.hear() {
            ToClient::BlockResult(piece) => assert!(waits.remove(&piece.request_id)),
            ToClient::Failed(no) => return Err(no.message.into()),
            _ => {}
        }
    }
    client.shows(view, "typed");
    // And other calls are answered.
    assert!(listed(&mut client).is_empty());
    let said = read(&mut client, READ, &json!(Named { id: open[0] }));
    let piece = said.ok().and_then(|said| read_came(&said.bytes));
    assert!(piece.is_none_or(|piece| piece.bytes.iter().all(|byte| *byte == 7)));
    Ok(())
}
