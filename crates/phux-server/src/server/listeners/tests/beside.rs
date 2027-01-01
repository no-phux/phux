//! A port for devices while a server of phux 1.x has the one they know.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::net::UnixListener;

use phux_config::socket::LINE_ONE_SOCKET;
use phux_protocol::wire::RemoteListenerSlot;
use phux_protocol::wire::RemoteListenerTransport::Quic;

use super::site::listens;
use super::*;
use crate::policy::PolicyPosture;
use crate::runtime::listeners::{AutoOverlayPorts, serve_auto_overlay_listeners};
use phux_edge::runtime::posture::auto_overlay_allowed;

/// A port that is held, and the address of the one beside it.
fn held() -> Tested<(UdpSocket, SocketAddr)> {
    loop {
        let held = UdpSocket::bind("127.0.0.1:0")?;
        let mut beside = held.local_addr()?;
        let Some(port) = beside.port().checked_add(2) else {
            continue;
        };
        beside.set_port(port);
        if UdpSocket::bind(beside).is_ok() {
            return Ok((held, beside));
        }
    }
}

impl Site {
    /// Have a 1.x server beside this one, until that is dropped.
    fn has_an_old_one(&self) -> Tested<UnixListener> {
        let at = self.dir().join("phux2.sock");
        let old = UnixListener::bind(at.with_file_name(LINE_ONE_SOCKET))?;
        self.place.host.with(|server, _| server.at = at);
        Ok(old)
    }
}

/// It is let in there like anywhere, and stays when the port closes.
#[tokio::test(start_paused = true)]
async fn a_device_comes_in_beside_a_1x_server() -> Tested {
    local(async {
        let mut site = Site::new().await?;
        let (held, beside) = held()?;
        let _old = site.has_an_old_one()?;
        site.waits_for(held.local_addr()?).await?;
        let slot = listens(&site.place, Quic, |slot| slot.instead_of.is_some()).await?;
        assert!(slot.bound, "{slot:?}");
        assert_eq!(slot.addr, Some(beside.to_string()));
        let held = Some(held.local_addr()?.to_string());
        assert_eq!(slot.instead_of, held);

        site.addr = beside;
        let (way, _) = site.pair("phone", &["*@global"])?;
        let mut far = Far::dial(&way).await?;
        far.greet().await?;
        let mut stranger = way.clone();
        stranger.identity = Some(TlsClientIdentity::None);
        let heard = async { Far::dial(&stranger).await?.greet().await };
        assert!(heard.await.is_err(), "it has no record");

        site.stops_waiting().await;
        far.send(ask::Ping { nonce: 7 }).await?;
        assert!(matches!(far.hear().await?, ToClient::Pong(_)));
        let late = tokio::time::timeout(Duration::from_secs(1), Far::dial(&way));
        assert!(!matches!(late.await, Ok(Ok(_))), "nobody new comes in");
        Ok(())
    })
    .await
}

/// No third one is looked for, and nothing opens where no 1.x server is.
#[tokio::test(start_paused = true)]
async fn no_other_port_is_opened() -> Tested {
    local(async {
        let mut site = Site::new().await?;
        let (held, beside) = held()?;
        let taken = UdpSocket::bind(beside)?;
        site.waits_for(held.local_addr()?).await?;
        site.stops_waiting().await;
        let rows = |server: &mut Server| server.reached_at.read();
        let report = site.place.host.with(|server, _| rows(server));
        assert_eq!(report.stand_ins().count(), 0);

        let _old = site.has_an_old_one()?;
        site.waits_for(held.local_addr()?).await?;
        let slot = listens(&site.place, Quic, |slot| slot.instead_of.is_some()).await?;
        assert!(!slot.bound && !slot.is_unhealthy(), "{slot:?}");
        assert_eq!(slot.addr, Some(taken.local_addr()?.to_string()));
        Ok(())
    })
    .await
}

/// Somebody had it only for a while.
#[tokio::test(start_paused = true)]
async fn the_port_beside_it_is_taken_once_it_is_free() -> Tested {
    local(async {
        let mut site = Site::new().await?;
        let (held, beside) = held()?;
        let taken = UdpSocket::bind(beside)?;
        let _old = site.has_an_old_one()?;
        site.waits_for(held.local_addr()?).await?;
        let slot = listens(&site.place, Quic, |slot| slot.instead_of.is_some()).await?;
        assert!(!slot.bound && slot.waiting.is_some(), "{slot:?}");
        drop(taken);
        let is_open = |slot: &RemoteListenerSlot| slot.instead_of.is_some() && slot.bound;
        let slot = listens(&site.place, Quic, is_open).await?;
        assert_eq!(slot.addr, Some(beside.to_string()));
        site.addr = beside;
        let (way, _) = site.pair("phone", &["*@global"])?;
        Far::dial(&way).await?.greet().await?;
        Ok(())
    })
    .await
}

/// The address that a server finds by itself is as good as one in the config,
/// where the person lets paired devices in and did not turn that off.
#[tokio::test(start_paused = true)]
async fn one_that_opens_by_itself_has_its_second_port_too() -> Tested {
    local(async {
        let site = Site::new().await?;
        let _old = site.has_an_old_one()?;
        let (held, beside) = held()?;
        let ports = AutoOverlayPorts {
            ws: None,
            quic: Some(held.local_addr()?.port()),
        };
        let serve = |posture, is_off| {
            let may = auto_overlay_allowed(ports, is_off, posture, false, true);
            let home = site.outside.clone();
            let found = || vec![Ipv4Addr::LOCALHOST.into()];
            tokio::task::spawn_local(async move {
                serve_auto_overlay_listeners(may, ports, found, &home).await
            })
        };
        let rows = |server: &mut Server| server.reached_at.read();
        let shut = [(PolicyPosture::Local, false), (PolicyPosture::Paired, true)];
        for (posture, is_off) in shut {
            let task = serve(posture, is_off);
            // A closed one looks for no address, so it has nothing to wait for.
            tokio::task::yield_now().await;
            let report = site.place.host.with(|server, _| rows(server));
            assert_eq!(report.stand_ins().count(), 0, "{posture:?} {is_off}");
            task.abort();
        }
        let task = serve(PolicyPosture::Paired, false);
        listens(&site.place, Quic, |slot| slot.instead_of.is_some()).await?;
        let report = site.place.host.with(|server, _| rows(server));
        let beside_it = report.listeners.iter();
        let beside_it = beside_it.filter(|slot| slot.instead_of.is_some());
        let open: Vec<_> = beside_it.map(|slot| (slot.bound, &slot.addr)).collect();
        assert_eq!(open, [(true, &Some(beside.to_string()))]);
        task.abort();
        Ok(())
    })
    .await
}
