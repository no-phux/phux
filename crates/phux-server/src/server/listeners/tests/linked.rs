//! A device that goes on from here to a computer that is linked. What is there
//! hears it as the owner's own program, so it is told how much of one it is.

use std::os::unix::fs::PermissionsExt as _;

use phux_protocol::v2::server::HelloOk;
use phux_protocol::v2::{HostKey, InstanceId, ToServer};

use super::*;
use crate::workload::PAIRED_DEVICE_SCOPE;

/// The first answer of a server that holds a client to `within`.
fn answer(within: Option<&str>) -> ToClient {
    let ok = HelloOk {
        major: 2,
        minor: 0,
        patch: 0,
        server: InstanceId::from_bytes([1; 16]),
        max_chunk_bytes: 65_536,
        compression: None,
        typed_stream: None,
        typed_resumed: None,
        host: HostKey::from_bytes([2; 16]),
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

impl Site {
    /// Link a computer that says that, and writes down what it hears.
    fn links(&self, answer: &ToClient) -> Tested {
        let mut said = BytesMut::new();
        answer.encode(&mut said)?;
        let dir = self.dir();
        std::fs::write(dir.join("said"), said)?;
        let there = format!(
            "#!/bin/sh\ncat '{0}/said' &\nexec cat > '{0}/heard'\n",
            dir.display()
        );
        std::fs::write(dir.join("ssh"), there)?;
        std::fs::set_permissions(dir.join("ssh"), std::fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    /// All that the computer there has heard, once that is something.
    async fn heard(&self) -> Tested<Vec<ToServer>> {
        let heard = async {
            loop {
                let bytes = std::fs::read(self.dir().join("heard")).unwrap_or_default();
                let mut bytes = BytesMut::from(&*bytes);
                let mut all = Vec::new();
                while let Ok(Some(frame)) = split_frame(&mut bytes) {
                    all.push(ToServer::decode(&frame.freeze())?);
                }
                if !all.is_empty() {
                    return Ok(all);
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(SOON, heard).await?
    }
}

/// Ask for the way, and say hello on it like one who may do everything, with
/// something behind it that must not be heard before the answer.
async fn goes_on(far: &mut Far) -> Tested {
    let to = ask::To {
        request_id: 1,
        computer: "box".to_owned(),
    };
    far.send(to).await?;
    let done = far.hear().await?;
    assert!(matches!(done, ToClient::Done(_)), "{done:?}");
    let hello = Hello {
        within: Some(vec!["*@global".to_owned()]),
        ..Hello::new("far")
    };
    far.send(hello).await?;
    far.send(ask::Ping { nonce: 1 }).await
}

fn words(heard: &ToServer) -> Option<&[String]> {
    match heard {
        ToServer::Client(FromClient::Hello(hello)) => hello.within.as_deref(),
        _ => None,
    }
}

#[tokio::test(start_paused = true)]
async fn it_may_do_there_what_its_record_says_until_that_goes() -> Tested {
    local(async {
        let site = Site::new().await?;
        site.links(&answer(Some("observe@host")))?;
        let ours = format!("*@session:{}", site.place.ours);
        let (way, id) = site.pair("looks", &["observe@host:box", &ours])?;
        let mut far = Far::dial(&way).await?;
        goes_on(&mut far).await?;
        assert!(matches!(far.hear().await?, ToClient::HelloOk(_)));
        let heard = site.heard().await?;
        assert_eq!(words(&heard[0]), Some(&["observe@host".to_owned()][..]));

        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        assert!(far.frame().await?.is_none(), "it goes on");
        Ok(())
    })
    .await
}

/// A phux there which knows nothing of this would let it do everything.
#[tokio::test(start_paused = true)]
async fn it_hears_when_the_computer_there_is_too_old() -> Tested {
    local(async {
        let site = Site::new().await?;
        site.links(&answer(None))?;
        let (way, _) = site.pair("looks", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        goes_on(&mut far).await?;
        let ToClient::Failed(no) = far.hear().await? else {
            return Err("it was let in".into());
        };
        assert!(no.message.contains("has to be updated"), "{no:?}");
        assert!(far.frame().await?.is_none());
        assert_eq!(site.heard().await?.len(), 1, "more than HELLO");
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_device_of_the_owner_does_everything_there() -> Tested {
    local(async {
        let site = Site::new().await?;
        site.links(&answer(None))?;
        let (way, _) = site.pair("phone", &[PAIRED_DEVICE_SCOPE])?;
        let mut far = Far::dial(&way).await?;
        goes_on(&mut far).await?;
        let said = far.hear().await?;
        assert!(matches!(said, ToClient::HelloOk(_)), "{said:?}");
        Ok(())
    })
    .await
}

/// As if there were none of that name.
#[tokio::test(start_paused = true)]
async fn who_has_nothing_there_does_not_learn_of_it() -> Tested {
    local(async {
        let site = Site::new().await?;
        site.links(&answer(None))?;
        let ours = format!("*@session:{}", site.place.ours);
        let (way, _) = site.pair("guest", &[&ours])?;
        let mut why = Vec::new();
        for computer in ["box", "none"] {
            let mut far = Far::dial(&way).await?;
            let to = ask::To {
                request_id: 1,
                computer: computer.to_owned(),
            };
            far.send(to).await?;
            let ToClient::Failed(no) = far.hear().await? else {
                return Err("it was not refused".into());
            };
            assert!(far.frame().await?.is_none());
            why.push(no.message.replace(computer, ""));
        }
        assert_eq!(why[0], why[1]);
        Ok(())
    })
    .await
}
