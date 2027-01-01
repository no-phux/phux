//! A QUIC listener for one attach: `phux attach --ssh`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Opens one. It lets in only who has the token of the answer, and closes
/// when nobody was connected for a while.
///
/// Called with an [`Asked`], it answers an [`Opened`] in
/// [`JSON`](super::JSON). It is for the owner alone, at that computer or
/// through one it is linked to: a device that is connected by the network opens
/// no more ways in, whatever it may do.
pub const OPEN: &str = "host.open_listener";

/// What [`OPEN`] is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Asked {
    /// The first and the last UDP port that will do. Without it any that is
    /// free.
    #[serde(default)]
    pub port_range: Option<(u16, u16)>,
    /// How many seconds it stays open with nobody connected. 0 is two
    /// minutes, and more than an hour is an hour.
    #[serde(default)]
    pub linger_secs: u32,
}

/// What [`OPEN`] answers: where to dial, and how to be let in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// `quic`.
    pub transport: String,
    /// The UDP port, at every address of that computer.
    pub port: u16,
    /// The certificate to expect there.
    pub cert_fingerprint: String,
    /// What lets one in, in hex.
    pub token: String,
    /// What the server calls whoever comes with it.
    pub credential_id: String,
    /// How many seconds it stays open with nobody connected.
    pub linger_secs: u64,
}

impl fmt::Debug for Opened {
    /// Without the token.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened")
            .field("port", &self.port)
            .field("credential_id", &self.credential_id)
            .finish_non_exhaustive()
    }
}
