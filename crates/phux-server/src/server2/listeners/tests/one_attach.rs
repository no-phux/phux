//! A way in for one attach: who may open it, whom it lets in, and that nothing
//! of it stays.

use std::net::{Ipv6Addr, UdpSocket};
use std::time::Duration;

use phux_dial::TlsClientIdentity;
use phux_dial::quic::QuicDial;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient, Hello};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::host::one_attach::{Asked, OPEN, Opened};
use phux_protocol::v2::server::{Failed, ToClient};

use super::site::{Far, SOON, Site, TOKEN, local};
use crate::server2::rights::tests::guest::{Tested, why};

fn opens(asked: Asked, request_id: u32) -> FromClient {
    ask::BlockCall {
        request_id,
        caller: None,
        operation: wire::OperationId::from_bytes([7; 16]),
        to: Box::new(ask::Target::Host),
        method: OPEN.to_owned(),
        args: wire::Opaque::new(JSON, serde_json::json!(asked).to_string()),
        within_ms: None,
        confirm: None,
        asked_by: None,
    }
    .into()
}

fn opened(answer: Result<ToClient, Failed>) -> Tested<Opened> {
    match answer {
        Ok(ToClient::BlockResult(said)) => Ok(serde_json::from_slice(&said.result.bytes)?),
        Ok(other) => Err(format!("no door: {other:?}").into()),
        Err(no) => Err(no.message.into()),
    }
}

/// Whether a server lets that dial in.
async fn enters(way: &QuicDial) -> bool {
    let greeted = async {
        let mut far = Far::dial(way).await?;
        far.send(Hello::new("far")).await?;
        far.frame().await?.ok_or_else(|| "nothing".into())
    };
    let greeted: Tested<_> = greeted.await;
    greeted.is_ok()
}

/// Only with its own token, and only a device that is paired.
#[tokio::test(start_paused = true)]
async fn it_lets_in_who_has_its_token_and_a_record() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut owner = site.owner();
        let door = opened(owner.ask(|n| opens(Asked::default(), n)).await?)?;
        let (known, _) = site.pair("known", &["*@global"])?;
        let token = Some(hex::decode(&door.token)?);
        let mut there = known.clone();
        there.addr.set_port(door.port);
        // The token of all other ways is none here, and that of here none there.
        assert!(!enters(&there).await);
        let mut elsewhere = known.clone();
        elsewhere.token.clone_from(&token);
        assert!(!enters(&elsewhere).await);
        assert_eq!(known.token, Some(TOKEN.to_vec()));

        there.token = token;
        let mut nobody = there.clone();
        nobody.identity = Some(TlsClientIdentity::None);
        assert!(!enters(&nobody).await);
        let mut far = Far::dial(&there).await?;
        far.greet().await?;
        // It came by the network, and so opens no other.
        let no = far.ask(|n| opens(Asked::default(), n)).await?;
        assert_eq!(no.err().as_ref().map(why).as_deref(), Some("refused"));
        Ok(())
    })
    .await
}

/// Until nothing listens at `port`, which has to be before `SOON`.
async fn is_free(port: u16) -> Tested {
    let freed = async {
        while UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)).is_err() {
            tokio::task::yield_now().await;
        }
    };
    Ok(tokio::time::timeout(SOON, freed).await?)
}

/// It closes by itself: after its time when nobody came, and with the server.
#[tokio::test(start_paused = true)]
async fn nothing_listens_once_it_is_over() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut owner = site.owner();
        let mut opens_one = async || {
            let asked = Asked {
                port_range: None,
                linger_secs: 600,
            };
            opened(owner.ask(|n| opens(asked, n)).await?)
        };
        let unused = opens_one().await?.port;
        assert!(UdpSocket::bind((Ipv6Addr::UNSPECIFIED, unused)).is_err());
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(599)).await;
        tokio::task::yield_now().await;
        assert!(UdpSocket::bind((Ipv6Addr::UNSPECIFIED, unused)).is_err());
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::time::resume();
        is_free(unused).await?;

        let last = opens_one().await?.port;
        site.outside.stop.cancel();
        is_free(last).await
    })
    .await
}

/// Whoever is connected from elsewhere opens no more ways in, not even through
/// a linked computer, which is at the socket here.
#[tokio::test(start_paused = true)]
async fn only_the_owner_opens_one() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (dial, _) = site.pair("all", &["*@global"])?;
        let mut far = Far::dial(&dial).await?;
        far.greet().await?;
        let no = far.ask(|n| opens(Asked::default(), n)).await?;
        let no = no.err().ok_or("it was opened from elsewhere")?;
        assert_eq!(why(&no), "refused", "{no:?}");
        let mut passed_on = site.place.passed_on(&["*@global"]);
        let no = passed_on.ask(|n| opens(Asked::default(), n)).await?;
        assert_eq!(no.err().as_ref().map(why).as_deref(), Some("refused"));
        let mut guest = site.place.guest(&["observe,input@global"])?;
        let no = guest.ask(|n| opens(Asked::default(), n)).await?;
        assert_eq!(no.err().as_ref().map(why).as_deref(), Some("not_allowed"));
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_port_that_can_not_be_had_is_refused() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut owner = site.owner();
        let mut asks = async |port_range| {
            let asked = Asked {
                port_range,
                linger_secs: 0,
            };
            Tested::Ok(opened(owner.ask(|n| opens(asked, n)).await?))
        };
        let port = asks(None).await??.port;
        for (first, last) in [(0, 5), (9, 3), (port, port)] {
            assert!(asks(Some((first, last))).await?.is_err(), "{first}-{last}");
        }
        Ok(())
    })
    .await
}

/// `[policy] mode = "local"` lets nobody else in, by whatever way.
#[tokio::test(start_paused = true)]
async fn a_server_for_this_user_alone_opens_none() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut alone = site.outside.clone();
        alone.listening = super::asked(super::Listen::default(), false)?
            .1
            .ok_or("no listeners")?;
        let host = &site.place.host;
        host.with(|server, _| server.outside = Some(alone));
        let mut owner = site.owner();
        let no = opened(owner.ask(|n| opens(Asked::default(), n)).await?);
        let no = no.err().ok_or("it was opened")?.to_string();
        assert!(no.contains("mode = \"paired\""), "{no}");
        Ok(())
    })
    .await
}
