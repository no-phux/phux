//! Who comes in on a WebSocket.

use bytes::BytesMut;
use futures_util::{SinkExt as _, StreamExt as _};
use phux_dial::CertTrust;
use phux_dial::ws::{self, WsDial};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{FromClient, Hello};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::FrameKind;
use tokio_tungstenite::tungstenite::Message;

use super::Tested;
use super::site::{SOON, Site, TOKEN, local};

/// A WebSocket leads to the same place, with the same record.
#[tokio::test(start_paused = true)]
async fn a_web_socket_is_let_in_like_quic() -> Tested {
    local(async {
        let site = Site::new().await?;
        let looks = format!("inventory,observe@session:{}", site.place.ours);
        let (way, _) = site.pair("browser", &[&looks])?;
        let way = WsDial {
            url: format!("wss://{}", site.web),
            token: Some(hex::encode(TOKEN)),
            trust: CertTrust::SkipVerify,
            tls_server_name: None,
            identity: way.identity,
        };
        // Without its certificate it is nobody.
        let stranger = WsDial {
            identity: None,
            ..way.clone()
        };
        assert!(ws::dial(&stranger).await.is_err());
        let mut far = ws::dial(&way).await?;
        let mut hello = BytesMut::new();
        FromClient::from(Hello::new("far")).encode(&mut hello)?;
        far.send(Message::Binary(hello.freeze())).await?;
        let heard = tokio::time::timeout(SOON, far.next()).await?;
        let heard = heard.ok_or("it hung up")??.into_data();
        let heard = wire::FromServer::decode(&heard)?;
        let wire::FromServer::Client(ToClient::HelloOk(_)) = heard else {
            return Err(format!("not let in: {heard:?}").into());
        };
        assert_eq!(site.devices(), 1);
        Ok(())
    })
    .await
}

/// It reads one frame in each message, and no more.
#[tokio::test(start_paused = true)]
async fn an_app_of_1x_on_a_web_socket_is_told_to_update() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, _) = site.pair("old", &["*@global"])?;
        let way = WsDial {
            url: format!("wss://{}", site.web),
            token: Some(hex::encode(TOKEN)),
            trust: CertTrust::SkipVerify,
            tls_server_name: None,
            identity: way.identity,
        };
        let mut far = ws::dial(&way).await?;
        let mut hello = BytesMut::new();
        let old = Hello {
            major: 1,
            ..Hello::new("old")
        };
        FromClient::from(old).encode(&mut hello)?;
        far.send(Message::Binary(hello.freeze())).await?;
        let heard = tokio::time::timeout(SOON, far.next()).await?;
        let heard = heard.ok_or("it hung up")??.into_data();
        let (FrameKind::Error { message, .. }, rest) = FrameKind::decode(&heard)? else {
            return Err("not an error".into());
        };
        assert!(message.contains("update phux"), "{message}");
        assert!(rest.is_empty(), "{rest:?}");
        Ok(())
    })
    .await
}
