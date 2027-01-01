//! Connections that go on from here to a computer that is linked.

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use phux_core::block::{BlockKey, HostKey as CoreHost};
use phux_protocol::v2::client::Hello;
use phux_protocol::v2::server::HelloOk;
use phux_protocol::v2::{
    FromClient, FromServer, HostKey, InstanceId, ToClient, ToServer as Heard, VERSION,
};
use phux_protocol::wire::framing::split_frame;

use super::*;
use crate::process::hands::give;
use crate::workload::tickets::{GuestState, Invite, May, guests, invite};

/// Shorter than somebody has to read the last that is said.
const AT_ONCE: Duration = Duration::from_millis(1500);

const THERE: HostKey = HostKey::from_bytes([2; 16]);

/// The first answer of a server that holds a client to `within`.
fn welcome(within: Option<&str>) -> ToClient {
    let ok = HelloOk {
        major: VERSION.major,
        minor: 0,
        patch: 0,
        server: InstanceId::from_bytes([1; 16]),
        max_chunk_bytes: 65_536,
        compression: None,
        typed_stream: None,
        typed_resumed: None,
        host: THERE,
        client: 1,
        you: None,
        features: None,
        program: "a test".to_owned(),
        within: within.map(|words| vec![words.to_owned()]),
        may: None,
        held: None,
    };
    ok.into()
}

fn hello() -> Tested<BytesMut> {
    let hello = Hello {
        within: Some(vec!["*@global".to_owned()]),
        ..Hello::new("far")
    };
    let mut frame = BytesMut::new();
    FromClient::from(hello).encode(&mut frame)?;
    Ok(frame)
}

impl Server {
    /// The linked computer says that, and writes down what it hears.
    fn there_is(&self, answer: &ToClient) -> Tested {
        let mut said = BytesMut::new();
        answer.encode(&mut said)?;
        let dir = self.dir.path();
        std::fs::write(dir.join("said"), said)?;
        let there = format!(
            "#!/bin/sh\ncat '{0}/said' &\nexec cat > '{0}/heard'\n",
            dir.display()
        );
        std::fs::write(dir.join("ssh"), there)?;
        std::fs::set_permissions(dir.join("ssh"), std::fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    /// The rights that the first message claims there.
    async fn claimed(&self) -> Tested<Option<Vec<String>>> {
        let file = self.dir.path().join("heard");
        let first = async {
            loop {
                let mut heard = BytesMut::from(&*std::fs::read(&file).unwrap_or_default());
                if let Ok(Some(first)) = split_frame(&mut heard) {
                    return first.freeze();
                }
                tokio::task::yield_now().await;
            }
        };
        match Heard::decode(&tokio::time::timeout(SOON, first).await?)? {
            Heard::Client(FromClient::Hello(hello)) => Ok(hello.within),
            other => Err(format!("{other:?} came first").into()),
        }
    }

    /// Hand a connection over, as the `number`th.
    async fn carries(&mut self, number: u64, here: UnixStream, line: Value) -> Tested {
        give(
            &self.hands,
            &RefCell::default(),
            number,
            here.into_std()?.into(),
        )
        .await?;
        let mut line = line;
        line["carry"] = json!(number);
        line["fd"] = json!(number);
        self.says(&line).await
    }
}

/// What a client hears next. `None`: that was all.
fn read(frame: Option<BytesMut>) -> Tested<Option<ToClient>> {
    let Some(frame) = frame else { return Ok(None) };
    match FromServer::decode(&frame.freeze())? {
        FromServer::Client(said) => Ok(Some(said)),
        FromServer::Creator(said) => Err(format!("{said:?}").into()),
    }
}

/// A program here whose connection goes on.
struct Near(UnixStream, BytesMut);

impl Near {
    async fn hears(&mut self) -> Tested<Option<ToClient>> {
        loop {
            if let Some(frame) = split_frame(&mut self.1)? {
                return read(Some(frame));
            }
            if tokio::time::timeout(SOON, self.0.read_buf(&mut self.1)).await?? == 0 {
                return Ok(None);
            }
        }
    }
}

#[tokio::test]
async fn a_device_gets_there_with_what_it_may_do_and_no_longer_than_that() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        server.there_is(&welcome(Some("observe@host")))?;
        let (way, _) = server.pair("phone", &["observe@host:box"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        // The server has read a part of its next message already.
        far.to.write_all(&hello()?).await?;
        let mut had = [0; 7];
        here.read_exact(&mut had).await?;
        let had = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, had);
        let carry = json!({
            "guest": line["comes"], "to": "box", "request": 1, "within": ["observe@host"], "had": had
        });
        server.carries(1, here, carry).await?;
        let done = read(far.hears().await?)?;
        assert!(matches!(&done, Some(ToClient::Done(done)) if done.request_id == 1));
        let ok = read(far.hears().await?)?;
        assert!(matches!(ok, Some(ToClient::HelloOk(_))), "{ok:?}");
        let claimed = server.claimed().await?;
        assert_eq!(claimed, Some(vec!["observe@host".to_owned()]));
        let reached = server.hears("reached").await?;
        assert_eq!(reached, json!({ "reached": "box", "host": THERE }));

        server.forgets()?;
        server.hears("gone").await?;
        let last = tokio::time::timeout(AT_ONCE, far.hears()).await??;
        assert_eq!(last, None, "it goes on");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_server_there_that_holds_nobody_to_anything_is_too_old() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        server.there_is(&welcome(None))?;
        let (way, _) = server.pair("phone", &["observe@host:box"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        let carry = json!({
            "guest": line["comes"], "to": "box", "request": 1, "within": ["observe@host"], "had": ""
        });
        server.carries(1, here, carry).await?;
        far.to.write_all(&hello()?).await?;
        far.hears().await?;
        let Some(ToClient::Failed(no)) = read(far.hears().await?)? else {
            return Err("it was let in".into());
        };
        assert!(no.message.contains("has to be updated"), "{no:?}");
        assert_eq!(far.hears().await?, None);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn who_is_not_here_or_has_nothing_there_does_not_get_there() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        server.there_is(&welcome(Some("observe@host")))?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, here) = server.comes().await?;

        let to = |guest: &Value, within: Value| {
            json!({ "guest": guest, "to": "box", "request": 5, "within": within, "had": "" })
        };
        // One that nobody is, and one that would be the owner: both are only closed.
        let (near, other) = UnixStream::pair()?;
        server
            .carries(1, other, to(&json!(99), json!(["observe@host"])))
            .await?;
        assert!(Near(near, BytesMut::new()).hears().await?.is_none());
        let (near, other) = UnixStream::pair()?;
        server
            .carries(2, other, to(&line["comes"], Value::Null))
            .await?;
        assert!(Near(near, BytesMut::new()).hears().await?.is_none());

        server.carries(3, here, to(&line["comes"], json!([]))).await?;
        let Some(ToClient::Failed(no)) = read(far.hears().await?)? else {
            return Err("it got there".into());
        };
        assert_eq!(no.request_id, Some(5));
        assert!(no.message.contains("no computer called 'box'"), "{no:?}");
        assert!(!server.dir.path().join("heard").exists());
        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_program_here_goes_there_as_the_owner() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        server.there_is(&welcome(None))?;
        let (near, here) = UnixStream::pair()?;
        let mut near = Near(near, BytesMut::new());
        let to =
            |to: &str| json!({ "guest": null, "to": to, "request": 1, "within": null, "had": "" });
        server.carries(1, here, to("box")).await?;
        // Until then the server keeps its own.
        assert_eq!(server.hears("took").await?, json!({ "took": 1 }));
        near.0.write_all(&hello()?).await?;
        assert!(matches!(near.hears().await?, Some(ToClient::Done(_))));
        assert!(matches!(near.hears().await?, Some(ToClient::HelloOk(_))));
        assert_eq!(server.claimed().await?, Some(vec!["*@global".to_owned()]));

        let (near, here) = UnixStream::pair()?;
        server.carries(2, here, to("other")).await?;
        let no = Near(near, BytesMut::new()).hears().await?;
        assert!(matches!(no, Some(ToClient::Failed(_))), "{no:?}");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn it_says_what_is_there_and_does_what_the_config_says() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        // There is no ssh.
        server.says(&json!({ "computers": null, "ask": 3 })).await?;
        let said = server.hears("computers").await?;
        assert_eq!((&said["ask"], &said["why"]), (&json!(3), &Value::Null));
        assert_eq!(said["computers"][0]["name"], json!("box"));
        assert_eq!(said["computers"][0]["view"], Value::Null);
        assert!(said["computers"][0]["why"].is_string(), "{said}");
        server.says(&json!({ "config": null, "ask": 4 })).await?;
        let said = server.hears("config").await?;
        assert_eq!(said, json!({ "ask": 4, "config": true, "why": null }));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn whoever_was_invited_to_a_block_that_is_gone_has_nothing_left() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (host, former) = (CoreHost::from_bytes([7; 16]), CoreHost::from_bytes([8; 16]));
        let block = |byte| BlockKey::from_bytes([byte; 16]);
        let registry = server.paths.registry.clone();
        let invites = |host, block: BlockKey, name: &str| {
            let whom = Invite {
                host,
                block,
                called: "plan (@7)".to_owned(),
                may: May::Type,
                name: Some(name.to_owned()),
            };
            invite(&registry, &whom, 3600, 600)
        };
        invites(host, block(1), "stays")?;
        invites(host, block(2), "goes later")?;
        invites(host, block(3), "is gone")?;
        invites(former, block(1), "of another store")?;
        let file = server.dir.path().join("guests-of");
        std::fs::write(&file, former.to_string())?;

        let tokens = server.dir.path().join("tokens");
        let left = || -> Tested<Vec<String>> {
            let all = guests(&registry, &tokens)?.into_iter();
            let here = all.filter(|guest| guest.state == GuestState::Invited);
            let mut here: Vec<_> = here.map(|guest| guest.name).collect();
            here.sort();
            Ok(here)
        };
        let until = async |names: &[&str]| -> Tested {
            let is = async {
                while left()? != names {
                    tokio::task::yield_now().await;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::time::timeout(SOON, is)
                .await
                .map_err(|_| format!("there are {:?}", left()))?
        };
        let blocks = json!({ "host": host, "there": null });
        server.says(&json!({ "blocks": blocks })).await?;
        until(&["goes later (guest)", "is gone (guest)", "stays (guest)"]).await?;
        let there = [block(1), block(2)];
        server
            .says(&json!({ "blocks": { "host": host, "there": there } }))
            .await?;
        until(&["goes later (guest)", "stays (guest)"]).await?;
        assert_eq!(std::fs::read_to_string(&file)?, host.to_string());
        server.says(&json!({ "links_end": block(2) })).await?;
        until(&["stays (guest)"]).await?;
        Ok(())
    })
    .await
}
