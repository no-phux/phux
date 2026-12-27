//! `DATA_READ` and `DATA_WRITE` on a real 2.0 server.

use bytes::Bytes;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{DataRead, DataWrite, FromClient};
use phux_protocol::v2::server::{DataValue, ToClient};
use phux_protocol::wire::frame::ErrorCode;

use crate::client::Client;
use crate::server::Server;

type Tested = Result<(), Box<dyn std::error::Error>>;

const fn host() -> wire::DataAt {
    wire::DataAt::Host
}

fn write(client: &mut Client, key: &str, value: Option<&[u8]>, expected: Option<u64>) {
    write_at(client, host(), key, value, expected);
}

pub fn write_at(
    client: &mut Client,
    at: wire::DataAt,
    key: &str,
    value: Option<&[u8]>,
    expected: Option<u64>,
) {
    let value = value.map(|bytes| wire::Data(Bytes::copy_from_slice(bytes)));
    let wrote = client.ask(|request_id| {
        FromClient::DataWrite(DataWrite {
            request_id,
            caller: None,
            at: Box::new(at),
            key: key.to_owned(),
            value,
            expected,
            asked_by: None,
        })
    });
    assert!(wrote.is_ok(), "{wrote:?}");
}

pub fn read(client: &mut Client, key: &str, prefix: bool) -> Vec<DataValue> {
    read_at(client, host(), key, prefix)
}

pub fn read_at(client: &mut Client, at: wire::DataAt, key: &str, prefix: bool) -> Vec<DataValue> {
    let first = client.ask(|request_id| {
        FromClient::DataRead(DataRead {
            request_id,
            caller: None,
            at: Box::new(at),
            key: key.to_owned(),
            prefix: prefix.then_some(true),
            asked_by: None,
        })
    });
    let Ok(ToClient::DataValue(part)) = first else {
        panic!("{first:?}");
    };
    let mut rows = vec![part.clone()];
    let mut more = part.more == Some(true);
    while more {
        let ToClient::DataValue(next) = client.hear() else {
            panic!("a prefix read did not continue");
        };
        more = next.more == Some(true);
        rows.push(next);
    }
    rows
}

#[test]
fn a_value_is_read_back_in_parts_and_a_restart_keeps_it() -> Tested {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    write(&mut client, "note.a", Some(b"one"), Some(0));
    write(&mut client, "note.b", Some(b"two"), None);
    let rows = read(&mut client, "note.", true);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].more, Some(true));
    assert_ne!(rows[1].more, Some(true));
    assert_eq!(rows[0].key.as_deref(), Some("note.a"));
    assert_eq!(
        rows[1].value.as_ref().map(|data| data.0.as_ref()),
        Some(&b"two"[..])
    );

    let stale = client.ask(|request_id| {
        FromClient::DataWrite(DataWrite {
            request_id,
            caller: None,
            at: Box::new(host()),
            key: "note.a".to_owned(),
            value: Some(wire::Data(Bytes::from_static(b"no"))),
            expected: Some(0),
            asked_by: None,
        })
    });
    let failed = stale.unwrap_err();
    assert_eq!(failed.code, ErrorCode::PreconditionFailed);
    let refusal = failed.refusal.ok_or("it says no reason")?;
    assert_eq!(refusal.reason, "changed");
    assert_eq!(refusal.why, ["1"]);

    let reserved = client.ask(|request_id| {
        FromClient::DataWrite(DataWrite {
            request_id,
            caller: None,
            at: Box::new(host()),
            key: "phux.own".to_owned(),
            value: Some(wire::Data(Bytes::from_static(b"x"))),
            expected: Some(0),
            asked_by: None,
        })
    });
    assert_eq!(
        reserved.unwrap_err().refusal.map(|no| no.reason).as_deref(),
        Some("reserved")
    );

    let mut look = Client::that_looks(&server.socket());
    let denied = look.ask(|request_id| {
        FromClient::DataWrite(DataWrite {
            request_id,
            caller: None,
            at: Box::new(host()),
            key: "note.c".to_owned(),
            value: Some(wire::Data(Bytes::from_static(b"no"))),
            expected: Some(0),
            asked_by: None,
        })
    });
    assert_eq!(
        denied.unwrap_err().refusal.map(|no| no.reason).as_deref(),
        Some("not_allowed")
    );
    let seen = read(&mut look, "note.a", false);
    assert_eq!(
        seen[0].value.as_ref().map(|data| data.0.as_ref()),
        Some(&b"one"[..])
    );

    drop(client);
    drop(look);
    server.restart();
    let mut again = Client::new(&server.socket());
    let kept = read(&mut again, "note.a", false);
    assert_eq!(kept[0].revision, Some(1));
    assert_eq!(
        kept[0].value.as_ref().map(|data| data.0.as_ref()),
        Some(&b"one"[..])
    );
    Ok(())
}
