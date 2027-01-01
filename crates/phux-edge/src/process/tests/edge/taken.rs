//! What is sent after a command has taken a record back. Nothing tells the edge,
//! and it looks at the files only now and then.

use std::sync::Arc;

use futures_util::SinkExt as _;
use phux_core::block::{BlockKey, HostKey};
use phux_dial::CertTrust;
use phux_dial::tls::client_config;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpStream, UnixStream};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

use super::super::{SOON, Tested};
use super::{Far, MAX_FRAME_LEN, Server, frame, local};
use crate::auth::{list_credentials, revoke_credential};
use crate::transport::FrameReader as _;
use crate::workload::WorkloadRegistry;
use crate::workload::tickets::{Invite, May, end_guest, invite_to_browser};

/// All that is still to come of somebody, until their connection ends.
async fn rest(mut here: UnixStream) -> Tested<Vec<u8>> {
    let mut came = Vec::new();
    tokio::time::timeout(SOON, here.read_to_end(&mut came)).await??;
    Ok(came)
}

#[tokio::test]
async fn nothing_arrives_once_its_record_is_taken_back() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        for n in 0..5 {
            let (way, id) = server.pair(&format!("phone-{n}"), &["observe@global"])?;
            let mut far = Far::dial(&way).await?;
            far.to.write_all(&frame(9)).await?;
            let (_, mut here) = server.comes().await?;
            here.read_exact(&mut [0; 13]).await?;
            WorkloadRegistry::revoke(&server.paths.registry, &id)?;
            drop(far.to.write_all(&frame(9)).await);
            assert!(rest(here).await?.is_empty(), "{n}");
        }
        Ok(())
    })
    .await
}

#[tokio::test]
async fn nothing_arrives_once_its_token_is_taken_back() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (_, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        let tokens = server.dir.path().join("tokens");
        for one in list_credentials(&tokens)? {
            revoke_credential(&tokens, &one.id)?;
        }
        drop(far.to.write_all(&frame(9)).await);
        assert!(rest(here).await?.is_empty());
        Ok(())
    })
    .await
}

#[tokio::test]
async fn nothing_arrives_once_a_guest_is_sent_away() -> Tested {
    local(Box::pin(async {
        let mut server = Server::for_browsers().await?;
        let (registry, tokens) = (
            server.paths.registry.clone(),
            server.dir.path().join("tokens"),
        );
        let whom = Invite {
            host: HostKey::from_bytes([7; 16]),
            block: BlockKey::from_bytes([1; 16]),
            called: "plan (@7)".to_owned(),
            may: May::Look,
            name: None,
        };
        let made = invite_to_browser(&registry, &tokens, &whom, 3600, 600)?;
        let mut asks = format!("wss://{}/", server.addr).into_client_request()?;
        let (ticket, tab) = (made.secret_hex, hex::encode([5; 32]));
        let offers = format!("phux.v1, phux.ticket.{ticket}, phux.bearer.{tab}");
        let headers = asks.headers_mut();
        headers.insert("sec-websocket-protocol", offers.parse()?);
        let tls = Arc::new(client_config(&CertTrust::SkipVerify, None)?);
        let tcp = TcpStream::connect(server.addr).await?;
        let name = ServerName::try_from("localhost")?;
        let tls = TlsConnector::from(tls).connect(name, tcp).await?;
        let (mut far, _) = client_async(asks, tls).await?;
        let sent = || Message::Binary(frame(9).freeze());
        far.send(sent()).await?;
        let (_, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        end_guest(&registry, &tokens, &made.id)?;
        drop(far.send(sent()).await);
        assert!(rest(here).await?.is_empty());
        Ok(())
    }))
    .await
}

/// Each of those looks again is for everybody who is here.
#[tokio::test]
async fn who_may_stay_loses_nothing_while_others_have_to_go() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("stays", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (_, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        let all: Vec<u8> = (1..=200).flat_map(frame).collect();
        for n in 0..10 {
            let (_, id) = server.pair(&format!("goes-{n}"), &["observe@global"])?;
            let goes = async {
                tokio::task::yield_now().await;
                WorkloadRegistry::revoke(&server.paths.registry, &id)
            };
            let echoes = async {
                let mut came = vec![0; all.len()];
                here.read_exact(&mut came).await?;
                here.write_all(&came).await.map(|()| came)
            };
            let listens = async {
                for size in 1..=200 {
                    let next = far.from.read_frame_capped(MAX_FRAME_LEN).await?;
                    if next != Some(frame(size)) {
                        return Ok(Some(size));
                    }
                }
                Ok::<_, std::io::Error>(None)
            };
            let all_of_it = async { tokio::join!(goes, far.to.write_all(&all), echoes, listens) };
            let (revoked, written, came, heard) = tokio::time::timeout(SOON, all_of_it).await?;
            revoked?;
            written?;
            assert!(came? == all, "{n}: what it sent");
            assert_eq!(heard?, None, "{n}: what it was sent");
        }
        Ok(())
    })
    .await
}
