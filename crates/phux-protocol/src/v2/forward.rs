//! Ports of the machine a server runs on, for a client elsewhere, and ports
//! of that client's for the machine (`docs/ssh.md#forwarding-a-port`).
//!
//! These are methods of [`Target::Host`](super::Target::Host), asked and
//! answered in [`JSON`](super::host::JSON) but for the bytes themselves. All
//! take `Input` on the whole machine, and [`LIST`] takes `Inventory`.
//!
//! A client has at most [`MOST_OPEN`] connections open. Each way of one, up to
//! [`AT_ONCE`] pieces of at most [`MOST_BYTES`] are asked for or sent before the
//! first is answered. They leave a client all its other calls. The server does
//! them in the order in which they came, and what they carry waits behind
//! screens and every other answer. A connection that nobody
//! uses is closed: after a minute when it never was, and after five otherwise.
//! All of a client's end when it leaves, and none is ever taken up again: what
//! was sent last may or may not have arrived.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

/// What all of them begin with.
pub const FORWARDS: &str = "host.forward.";
/// Connect from the server to a [`Reach`], and answer the connection's number.
/// It is one of the machine's own ports, or what `[forward] allow` lists there.
pub const OPEN: &str = "host.forward.open";
/// The next bytes that came. Asked a [`Named`], it answers in [`BYTES`]
/// ([`read_came`]): some, the end, or none when none came for a while.
pub const READ: &str = "host.forward.read";
/// Send bytes. Called in [`BYTES`] with [`sent_bytes`], it answers `null` once
/// they are written.
pub const WRITE: &str = "host.forward.write";
/// End a connection. Called with a [`Named`], it answers `null`, also when
/// that is over already.
pub const CLOSE: &str = "host.forward.close";
/// Listen on a port of the machine itself.
///
/// Called with a [`ForwardSpec`], it answers the [`ForwardListener`]. Port 0 is
/// any that is free. Each connection there is one of this client's, which it
/// hears of with [`NEXT`].
///
/// [`ForwardSpec`]: crate::forward::ForwardSpec
/// [`ForwardListener`]: crate::forward::ForwardListener
pub const LISTEN: &str = "host.forward.listen";
/// Say that this client listens itself, for [`LIST`] to have it. Asked and
/// answered as [`LISTEN`].
pub const ANNOUNCE: &str = "host.forward.announce";
/// Who listens, and for what. Asked `{}`, it answers a list of
/// [`ForwardListener`](crate::forward::ForwardListener).
pub const LIST: &str = "host.forward.list";
/// End a listener. Called with a [`Named`], it answers `null`. The owner ends
/// any, and a device those of its own. What is connected goes on.
pub const STOP: &str = "host.forward.stop";
/// What happened to this client's listeners. Asked `{}`, it answers a [`News`],
/// or `null` when there was none for a while.
pub const NEXT: &str = "host.forward.next";

/// How [`READ`] is answered and [`WRITE`] asked.
pub const BYTES: &str = "host.forward/1";
/// Most bytes in one piece.
pub const MOST_BYTES: usize = 64 * 1024;
/// Most connections of one client.
pub const MOST_OPEN: usize = 32;
/// Most pieces of one connection that wait, each way.
pub const AT_ONCE: usize = 4;

/// What to connect to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// A TCP port.
    Tcp {
        /// `localhost`, `127.0.0.1`, `::1`, or the host of a listed one.
        host: String,
        /// The port.
        port: u16,
    },
    /// A Unix socket by its whole path.
    Unix(String),
}

/// A connection or a listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Its number, which no other gets while the server runs.
    pub id: u64,
}

/// What [`NEXT`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    /// Somebody connected to a listener.
    Accepted {
        /// Which.
        listener: u64,
        /// The connection.
        id: u64,
    },
    /// Another client ended a listener.
    Stopped {
        /// Which.
        listener: u64,
    },
}

/// Bytes of a connection, each way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// How many came before them on that way. One that is not next is an error,
    /// and ends the connection.
    pub at: u64,
    /// Nothing comes after them on that way.
    pub is_last: bool,
    /// At most [`MOST_BYTES`].
    pub bytes: Bytes,
}

/// What [`READ`] answers.
#[must_use]
pub fn came_bytes(piece: &Piece) -> Bytes {
    [
        &piece.at.to_be_bytes()[..],
        &[u8::from(piece.is_last)],
        &piece.bytes,
    ]
    .concat()
    .into()
}

/// What [`came_bytes`] wrote.
#[must_use]
pub fn read_came(bytes: &Bytes) -> Option<Piece> {
    let (at, rest) = bytes.split_first_chunk()?;
    let is_last = match rest.first()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let bytes = bytes.slice(9..);
    (bytes.len() <= MOST_BYTES).then_some(Piece {
        at: u64::from_be_bytes(*at),
        is_last,
        bytes,
    })
}

/// What [`WRITE`] is called with: a piece for the connection `id`.
#[must_use]
pub fn sent_bytes(id: u64, piece: &Piece) -> Bytes {
    [&id.to_be_bytes()[..], &came_bytes(piece)].concat().into()
}

/// What [`sent_bytes`] wrote.
#[must_use]
pub fn read_sent(bytes: &Bytes) -> Option<(u64, Piece)> {
    let (id, _) = bytes.split_first_chunk()?;
    Some((u64::from_be_bytes(*id), read_came(&bytes.slice(8..))?))
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::{MOST_BYTES, Piece, came_bytes, read_came, read_sent, sent_bytes};

    #[test]
    fn a_piece_reads_back_and_a_wrong_one_does_not() {
        let piece = Piece {
            at: 1 << 40,
            is_last: true,
            bytes: Bytes::from_static(b"ab"),
        };
        assert_eq!(read_sent(&sent_bytes(7, &piece)), Some((7, piece.clone())));
        assert_eq!(read_came(&came_bytes(&piece)), Some(piece.clone()));
        let long = Piece {
            bytes: vec![0; MOST_BYTES + 1].into(),
            ..piece
        };
        assert_eq!(read_came(&came_bytes(&long)), None);
        assert_eq!(read_came(&Bytes::from_static(&[0; 8])), None);
        assert_eq!(read_came(&Bytes::from_static(&[2; 9])), None);
        assert_eq!(read_sent(&Bytes::from_static(&[0; 7])), None);
    }
}
