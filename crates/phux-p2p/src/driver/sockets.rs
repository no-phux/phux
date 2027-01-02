//! The sockets that datagrams go through.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::net::UdpSocket;

/// Who a datagram is from, and its length.
pub(super) type Came = (SocketAddr, usize);

/// The sockets for datagrams, and where others on this network reach them.
pub(super) struct Sockets {
    bound: Option<SocketAddr>,
    v4: Option<UdpSocket>,
    v6: Option<UdpSocket>,
    pub(super) places: Vec<SocketAddr>,
}

impl Sockets {
    pub(super) async fn bind(bound: Option<SocketAddr>) -> io::Result<Self> {
        let (v4, v6) = match bound {
            Some(addr) => {
                let socket = UdpSocket::bind(addr).await?;
                if addr.is_ipv4() {
                    (Some(socket), None)
                } else {
                    (None, Some(socket))
                }
            }
            None => (
                Some(UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?),
                // Some computers have no IPv6 at all.
                UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).await.ok(),
            ),
        };
        let mut sockets = Self {
            bound,
            v4,
            v6,
            places: Vec::new(),
        };
        sockets.moved();
        Ok(sockets)
    }

    /// Looks where this computer is, and whether that is somewhere else.
    pub(super) fn moved(&mut self) -> bool {
        let here = |socket: &Option<UdpSocket>, far: IpAddr| {
            let local = socket.as_ref()?.local_addr().ok()?;
            let ip = if local.ip().is_unspecified() {
                way_out(far)?
            } else {
                local.ip()
            };
            Some(SocketAddr::new(ip, local.port()))
        };
        // Addresses for documentation: nothing is sent to them.
        let v4 = here(&self.v4, Ipv4Addr::new(192, 0, 2, 1).into());
        let v6 = here(
            &self.v6,
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(),
        );
        let places: Vec<_> = v4.into_iter().chain(v6).collect();
        let moved = places != self.places;
        self.places = places;
        moved && self.bound.is_none()
    }

    pub(super) async fn recv(&self, buffer: &mut [u8]) -> Came {
        loop {
            tokio::select! {
                () = readable(self.v4.as_ref()) => {}
                () = readable(self.v6.as_ref()) => {}
            }
            if let Some(came) = self.try_recv(buffer) {
                return came;
            }
        }
    }

    pub(super) fn try_recv(&self, buffer: &mut [u8]) -> Option<Came> {
        [&self.v4, &self.v6]
            .into_iter()
            .flatten()
            .find_map(|socket| {
                let (len, from) = socket.try_recv_from(buffer).ok()?;
                Some((from, len))
            })
    }

    /// Sends, or loses it as a network would: the endpoint sends again.
    pub(super) async fn send(&self, to: SocketAddr, data: &[u8]) {
        let socket = if to.is_ipv4() { &self.v4 } else { &self.v6 };
        if let Some(socket) = socket
            && let Err(error) = socket.send_to(data, to).await
        {
            tracing::trace!(%error, %to, "a datagram was not sent");
        }
    }
}

async fn readable(socket: Option<&UdpSocket>) {
    match socket {
        Some(socket) => drop(socket.readable().await),
        None => std::future::pending().await,
    }
}

/// The address that this computer would reach `far` from. Sends nothing.
fn way_out(far: IpAddr) -> Option<IpAddr> {
    let any: IpAddr = if far.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        Ipv6Addr::UNSPECIFIED.into()
    };
    let socket = std::net::UdpSocket::bind((any, 0)).ok()?;
    socket.connect((far, 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}
