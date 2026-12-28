//! What a server tells while a request waits for its answer.

use phux_client::blocks::Link;
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::{
    BlockKey, BlockRef, Change, Event, Extra, FromClient, HostKey, Opaque, Open, server,
};
use tokio::net::UnixListener;

use crate::upgrade::{greets, hears, says};

/// The answer has nothing of an event that overtook it, so whoever reads
/// first and then waits has to know of that one.
#[tokio::test]
async fn an_event_that_overtakes_an_answer_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("phux2.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let block = BlockKey::from_bytes([2; 16]);
    let server = async {
        let (mut client, _) = listener.accept().await.unwrap();
        greets(&mut client, 1).await;
        for overtaken in [false, true] {
            let FromClient::BlockRead(read) = hears(&mut client).await else {
                panic!("it did not read")
            };
            if overtaken {
                let change = Change::Custom {
                    block,
                    name: "said".to_owned(),
                };
                let event = Event {
                    change: Open::Known(change),
                    extra: Extra::default(),
                };
                let event = server::EventSent {
                    host: HostKey::from_bytes([1; 16]),
                    session: None,
                    view: None,
                    live: Some(1),
                    event: Box::new(event),
                    body: None,
                    more: None,
                    operation: None,
                };
                says(&mut client, event).await;
            }
            let answer = server::BlockResult {
                request_id: read.request_id,
                result: Opaque::new(JSON, "{}"),
                operation: None,
            };
            says(&mut client, answer).await;
        }
    };
    let reads = async {
        let mut link = Link::connect(&socket, "test").await.unwrap();
        let at = BlockRef {
            host: HostKey::from_bytes([1; 16]),
            block,
        };
        for told in [0, 1] {
            let args = Opaque::new(JSON, "{}");
            link.read_block(at, "read", args).await.unwrap();
            assert_eq!(link.news(), told);
        }
    };
    tokio::join!(server, reads);
}
