//! What the server asks of the edge, and has done by it.

use phux_core::block::{BlockKey, HostKey};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::super::{SOON, Tested};
use super::{Server, local};
use crate::workload::tickets::{Invite, May, invite};

/// Nobody is here, and the server asked for nothing to be watched.
#[tokio::test]
async fn who_is_paired_is_said_whenever_it_is_asked() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let who = json!({ "paired": null, "ask": 6 });
        server.says(&who).await?;
        let none = json!({
            "paired": [], "starts": [], "tailnet_owner": false, "why": null, "ask": 6
        });
        assert_eq!(server.hears("ask").await?, none);

        let (_, id) = server.pair("phone", &["observe,input@global"])?;
        let whom = Invite {
            host: HostKey::from_bytes([7; 16]),
            block: BlockKey::from_bytes([1; 16]),
            called: "plan (@7)".to_owned(),
            may: May::Start,
            name: None,
        };
        invite(&server.paths.registry, &whom, 3600, 600)?;
        server.says(&who).await?;
        let said = server.hears("ask").await?;
        let may = json!(["observe,input@global"]);
        let phone = json!({ "id": id, "kind": "human", "for": null, "may": may });
        assert_eq!(said["paired"], json!([phone]));
        assert_eq!(said["starts"][0]["block"], json!(whom.block));
        assert_eq!(said["starts"].as_array().map(Vec::len), Some(1));

        std::fs::write(&server.paths.registry, "{")?;
        server.says(&who).await?;
        let said = server.hears("ask").await?;
        assert_eq!(
            (&said["paired"], &said["starts"]),
            (&json!(null), &json!(null))
        );
        assert!(said["why"].is_string(), "{said}");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_phone_that_is_away_gets_two_counts_and_nothing_else() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let gateway = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/push", gateway.local_addr()?);
        let to = json!({ "gateway": url, "grant": "0123456789abcdef", "host": "mini" });
        server.says(&json!({ "grant": to, "ask": 9 })).await?;
        let said = server.hears("grant").await?;
        assert_eq!(said, json!({ "grant": true, "why": null, "ask": 9 }));
        // What is of no use is said, and ends nothing.
        let bad = json!({ "gateway": "http://push.example" });
        server.says(&json!({ "grant": bad, "ask": 10 })).await?;
        let said = server.hears("grant").await?;
        assert_eq!(said["grant"], json!(false));
        assert!(said["why"].is_string());
        let push = |to, waiting| json!({ "push": { "to": to, "waiting": waiting, "working": 1 } });
        server.says(&push(&bad, 2)).await?;
        server.says(&push(&to, 2)).await?;
        // The gateway is slow. Only the newest of what comes meanwhile is posted.
        let (mut first, request) = posted(&gateway).await?;
        for waiting in [3, 4] {
            server.says(&push(&to, waiting)).await?;
        }
        server.says(&json!({ "grant": to, "ask": 11 })).await?;
        server.hears("grant").await?;
        first.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").await?;
        let (_second, later) = posted(&gateway).await?;
        for (request, waiting) in [(request, 2), (later, 4)] {
            assert!(request.starts_with("POST /push HTTP/1.1\r\n"), "{request}");
            assert!(request.contains("Bearer 0123456789abcdef\r\n"), "{request}");
            let body = request.split("\r\n\r\n").nth(1).ok_or("no body")?;
            let counts = json!({
                "schema_version": 1, "host": "mini", "waiting": waiting, "working": 1
            });
            assert_eq!(serde_json::from_str::<Value>(body)?, counts);
        }
        Ok(())
    })
    .await
}

/// The next request, whole, and the connection it came on.
async fn posted(gateway: &TcpListener) -> Tested<(TcpStream, String)> {
    let (mut post, _) = tokio::time::timeout(SOON, gateway.accept()).await??;
    let mut request = String::new();
    while !request.ends_with('}') {
        let mut some = [0; 512];
        let read = tokio::time::timeout(SOON, post.read(&mut some)).await??;
        assert_ne!(read, 0, "{request}");
        request.push_str(std::str::from_utf8(&some[..read])?);
    }
    Ok((post, request))
}
