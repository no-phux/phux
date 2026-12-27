//! Which side to update when a server speaks another protocol major.
//!
//! The server turns such a client away with `VERSION_INCOMPATIBLE` and says
//! what it speaks. That sentence is all a client gets, so it is read here once
//! for every client. Advice built on it never tells anyone to stop a server:
//! the programs running in it would end, and a newer server needs nothing.

use phux_protocol::PROTOCOL_VERSION;

/// Which side is the older one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Older {
    /// This client. The server speaks this newer major.
    Client(u16),
    /// The server, which speaks this older major.
    Server(u16),
    /// The refusal does not say.
    Unknown,
}

/// The side a `VERSION_INCOMPATIBLE` message says is the older one, against
/// the major this build speaks.
#[must_use]
pub fn older_side(message: &str) -> Older {
    match server_major(message) {
        Some(major) if major > PROTOCOL_VERSION.major => Older::Client(major),
        Some(major) if major < PROTOCOL_VERSION.major => Older::Server(major),
        _ => Older::Unknown,
    }
}

/// The major in `server requires 2.x`, which every server's refusal has said
/// since 0.9.
#[must_use]
pub fn server_major(message: &str) -> Option<u16> {
    let (_, version) = message.split_once("server requires ")?;
    let (major, _) = version.split_once('.')?;
    major.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each server really says, 2.0's word for word
    /// (`phux_protocol::v2::refuse_version`).
    #[test]
    fn the_refusal_of_every_server_names_the_older_side() {
        for (message, older) in [
            (
                "incompatible protocol: client offered 1.4.0, server requires 2.x; update phux \
                 there; a program started before an update keeps the old version until it is \
                 started again",
                Older::Client(2),
            ),
            (
                "incompatible protocol: client offered 1.4.0, server requires 0.9.x; update the \
                 phux server so protocol major.minor match",
                Older::Server(0),
            ),
            ("server requires 12.x", Older::Client(12)),
            ("server requires 1.x", Older::Unknown),
            ("server requires more.x", Older::Unknown),
            ("this server predates session records", Older::Unknown),
        ] {
            assert_eq!(older_side(message), older, "{message}");
        }
    }
}
