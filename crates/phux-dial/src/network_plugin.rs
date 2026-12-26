//! Managed TCP handoff. The private datagram socket carries only routing
//! metadata and descriptors; TLS and authentication stay inside phux.

use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::net::{IpAddr, SocketAddr};
use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::time::Duration;

use phux_config::machine_policy::NetworkPlugin;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
use sha2::{Digest, Sha256};
use tokio::io::Interest;
use tokio::net::{TcpStream, UnixDatagram};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(test)]
mod tests;

#[derive(serde::Deserialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
enum Reply {
    Bound {
        local: SocketAddr,
    },
    Connected {
        peer: SocketAddr,
        #[serde(default)]
        ack: bool,
    },
    Refused {
        reason: String,
    },
}

#[derive(Debug)]
struct Channel {
    socket: UnixDatagram,
    child: Mutex<Option<Child>>,
}

impl Channel {
    async fn start(
        plugin: &NetworkPlugin,
        direction: &str,
        host: &str,
        port: u16,
    ) -> io::Result<Self> {
        if let Some(pin) = &plugin.sha256 {
            let bytes = tokio::fs::read(&plugin.path).await?;
            if !hex::encode(Sha256::digest(bytes)).eq_ignore_ascii_case(pin) {
                return Err(io::Error::other("network plugin sha256 mismatch"));
            }
        }
        let (socket, peer) = UnixDatagram::pair()?;
        let hints: Vec<_> = host.parse::<IpAddr>().into_iter().collect();
        let request = serde_json::json!({
            "version":1, "direction":direction, "host":host, "port":port,
            "transport":"ws", "ips":hints
        });
        // Before the plugin runs: it may refuse and go without reading this, and
        // sending to one that is gone throws away what it said.
        socket.send(request.to_string().as_bytes()).await?;
        let child = Command::new(&plugin.path)
            .args(&plugin.args)
            .env_clear()
            .stdin(OwnedFd::from(peer.into_std()?))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Self {
            socket,
            child: Mutex::new(Some(child)),
        })
    }

    async fn receive(&self) -> io::Result<(Reply, Option<OwnedFd>)> {
        // Neither a completed wait nor a disconnected socket should wake
        // the server's accept loop repeatedly after a provider exits.
        let mut slot = self.child.lock().await;
        let Some(child) = slot.as_mut() else {
            drop(slot);
            return std::future::pending().await;
        };
        let result = tokio::select! {
            biased;
            packet = self.socket.async_io(Interest::READABLE, || self.packet()) => packet,
            status = child.wait() => self.after_exit(status?),
        };
        if !result
            .as_ref()
            .is_err_and(|err| err.kind() != io::ErrorKind::PermissionDenied)
        {
            return result;
        }
        slot.take();
        drop(slot);
        result
    }

    // Drain handoffs queued before exit, including an explicit refusal.
    // Darwin can return a socket error here instead of WouldBlock.
    fn after_exit(&self, status: std::process::ExitStatus) -> io::Result<(Reply, Option<OwnedFd>)> {
        match self.packet() {
            Err(err) if err.kind() != io::ErrorKind::PermissionDenied => Err(io::Error::other(
                format!("network plugin exited: {status}: {err}"),
            )),
            packet => packet,
        }
    }

    fn packet(&self) -> io::Result<(Reply, Option<OwnedFd>)> {
        let mut bytes = [0; 4097];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let msg = recvmsg(
            &self.socket,
            &mut [IoSliceMut::new(&mut bytes)],
            &mut control,
            RecvFlags::empty(),
        )?;
        if msg.bytes > 4096 || !msg.flags.is_empty() {
            return Err(io::Error::other("invalid network plugin datagram"));
        }
        let fd = Self::descriptor(&mut control)?;
        let reply = serde_json::from_slice(&bytes[..msg.bytes])?;
        if let Reply::Refused { reason } = reply {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("network plugin refused: {reason:?}"),
            ));
        }
        Ok((reply, fd))
    }

    fn descriptor(control: &mut RecvAncillaryBuffer<'_>) -> io::Result<Option<OwnedFd>> {
        let mut fd = None;
        for ancillary in control.drain() {
            if let RecvAncillaryMessage::ScmRights(rights) = ancillary {
                for right in rights {
                    rustix::io::fcntl_setfd(&right, rustix::io::FdFlags::CLOEXEC)?;
                    if fd.replace(right).is_some() {
                        return Err(io::Error::other("extra network plugin descriptor"));
                    }
                }
            }
        }
        Ok(fd)
    }

    async fn connection(&self) -> io::Result<(TcpStream, SocketAddr)> {
        let (Reply::Connected { peer, ack }, Some(fd)) = self.receive().await? else {
            return Err(io::Error::other(
                "expected network plugin connected descriptor",
            ));
        };
        let stream = std::net::TcpStream::from(fd);
        if stream.peer_addr()? != peer {
            return Err(io::Error::other("network plugin peer mismatch"));
        }
        stream.set_nonblocking(true)?;
        let stream = TcpStream::from_std(stream)?;
        // Keep the sender's copy open until the descriptor is installed.
        // Older providers never read another datagram after handoff.
        if ack {
            handshake(self.socket.send(br#"{"status":"received"}"#)).await?;
        }
        Ok((stream, peer))
    }
}

async fn handshake<T>(future: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "network plugin handshake timed out",
            )
        })?
}

pub(super) async fn dial(plugin: &NetworkPlugin, host: &str, port: u16) -> io::Result<TcpStream> {
    handshake(async {
        let channel = Channel::start(plugin, "dial", host, port).await?;
        Ok(channel.connection().await?.0)
    })
    .await
}

/// One persistent plugin per managed listener.
#[derive(Debug)]
pub struct Listener(Channel, SocketAddr);

impl Listener {
    /// Start the plugin and validate its bound address.
    ///
    /// # Errors
    /// Fails closed on spawn, protocol or bind errors.
    pub async fn bind(plugin: &NetworkPlugin, addr: SocketAddr) -> io::Result<Self> {
        handshake(async {
            let channel =
                Channel::start(plugin, "listen", &addr.ip().to_string(), addr.port()).await?;
            let (Reply::Bound { local }, None) = channel.receive().await? else {
                return Err(io::Error::other("expected network plugin bound response"));
            };
            if addr.ip() != local.ip() || local.port() == 0 || (addr.port() != 0 && addr != local) {
                return Err(io::Error::other("network plugin bound the wrong address"));
            }
            Ok(Self(channel, local))
        })
        .await
    }

    /// Address reported by the plugin.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.1
    }

    /// Receive an accepted connection and its kernel-verified peer.
    ///
    /// # Errors
    /// Returns plugin refusals, exit and protocol errors.
    pub async fn accept(&self) -> io::Result<(TcpStream, SocketAddr)> {
        self.0.connection().await
    }
}
