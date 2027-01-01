//! What the edge and the server say to each other, a JSON object in each line.
//!
//! Every field is always there. Where `null` gives more than a value would, one
//! that is missing must not read as `null`: such a line is refused.

use phux_core::PrincipalId;
use phux_core::actor::PrincipalKind;
use phux_protocol::wire::RemoteListenerSlot;
use serde::{Deserialize, Deserializer, Serialize};

use crate::audit::{Entry, Transport};
use crate::auth::{ConnectionIdentity, Link};
use crate::policy::{Authority, ConnectionGrant, Revocation};

/// The longest line, its end included.
pub const LONGEST: usize = 1024 * 1024;

/// Who somebody proved to be, and what they may do. It is never the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Who {
    /// The credential they came with.
    pub id: String,
    /// What kind of party that is.
    pub kind: PrincipalKind,
    /// Whose grant they use, if it is somebody else's.
    #[serde(rename = "for", deserialize_with = "said")]
    pub on_behalf_of: Option<String>,
    /// What the owner calls them.
    #[serde(deserialize_with = "said")]
    pub label: Option<String>,
    /// What they may do, in the words of a record.
    pub may: Vec<String>,
    /// They only look, whatever they may do.
    pub looks: bool,
    /// When they have to go, in seconds since 1970. `null`: never.
    #[serde(deserialize_with = "said")]
    pub until: Option<i64>,
    /// The one thing that they see. `null`: whatever `may` says.
    #[serde(deserialize_with = "said")]
    pub shows: Option<Shows>,
    /// How they came.
    pub transport: Transport,
    /// From which address, where that is known.
    #[serde(deserialize_with = "said")]
    pub from: Option<std::net::IpAddr>,
}

/// What a browser link shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shows {
    /// It, as in a scope: `session:KEY` or `resource:KEY`.
    pub only: String,
    /// When the link was made, in milliseconds since 1970. What came to be
    /// later under the same key is something else.
    pub made: i64,
}

impl Who {
    /// `None` for the owner, whom nobody here can speak for.
    #[must_use]
    pub fn of(identity: &ConnectionIdentity, grant: &ConnectionGrant) -> Option<Self> {
        let PrincipalId::Credential(id) = grant.principal() else {
            return None;
        };
        let credential = identity.credential.as_ref();
        Some(Self {
            id: id.clone(),
            kind: grant.kind(),
            on_behalf_of: on_behalf_of(grant),
            label: credential.and_then(|credential| credential.subject.clone()),
            may: may(grant)?,
            looks: grant.is_view_only(),
            until: grant.expires_at.map(jiff::Timestamp::as_second),
            shows: credential.and_then(Link::of).map(|link| Shows {
                only: link.to.scope(),
                made: link.made.as_millisecond(),
            }),
            transport: Transport::of(identity.peer.transport),
            from: identity.peer.source_addr,
        })
    }
}

/// An `Option` that has to be written out. Without this, serde takes one that is
/// missing for `None`.
fn said<'de, D: Deserializer<'de>, T: Deserialize<'de>>(field: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(field)
}

/// A paired device, whether it is here or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Paired {
    /// Its credential.
    pub id: String,
    /// What kind of party that is.
    pub kind: PrincipalKind,
    /// Whose grant it uses, if it is somebody else's.
    #[serde(rename = "for")]
    pub on_behalf_of: Option<String>,
    /// What it may do, in the words of its record.
    pub may: Vec<String>,
}

impl Paired {
    /// `None` for the owner.
    #[must_use]
    pub fn of(grant: &ConnectionGrant) -> Option<Self> {
        let PrincipalId::Credential(id) = grant.principal() else {
            return None;
        };
        Some(Self {
            id: id.clone(),
            kind: grant.kind(),
            on_behalf_of: on_behalf_of(grant),
            may: may(grant)?,
        })
    }
}

/// What the edge says.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum ToServer {
    /// Its build, first of all.
    Edge {
        /// The same as the server's, or nothing more is said.
        edge: String,
    },
    /// Somebody is let in. Their bytes come over the descriptor of that number.
    Comes {
        /// Their number from now on.
        comes: u64,
        /// The number of the descriptor.
        fd: u64,
        /// Who it is.
        who: Who,
    },
    /// Their record was renewed.
    Stays {
        /// The number of somebody who is here.
        stays: u64,
        /// When they have to go now, as in [`Who::until`].
        until: Option<i64>,
    },
    /// Their record gives them nothing more.
    Gone {
        /// The number of somebody who is here.
        gone: u64,
        /// Why.
        why: Why,
    },
    /// Everybody who is paired, or `null` while that can't be read.
    Paired {
        /// All of them, each time.
        paired: Option<Vec<Paired>>,
    },
    /// What it saw, for the server's log.
    Audit {
        /// Without a time, which is the server's.
        audit: Entry,
    },
    /// Where this computer is reached, after each change and when asked.
    Listeners {
        /// The number of the question, if it was asked.
        #[serde(skip_serializing_if = "Option::is_none")]
        ask: Option<u64>,
        /// As `phux status` has them.
        listeners: Vec<RemoteListenerSlot>,
    },
}

/// Why somebody has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It was taken back, or gives less.
    Revoked,
    /// Its time is over.
    Expired,
}

impl From<Revocation> for Why {
    fn from(why: Revocation) -> Self {
        match why {
            Revocation::Revoked => Self::Revoked,
            Revocation::Expired => Self::Expired,
        }
    }
}

impl ToServer {
    /// The line for it, or `None` when it is too long for one. Nothing is left
    /// out for room: that could give more than the whole would.
    #[must_use]
    pub fn line(&self) -> Option<Vec<u8>> {
        let mut line = serde_json::to_vec(self).ok()?;
        line.push(b'\n');
        (line.len() <= LONGEST).then_some(line)
    }
}

/// What the server says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ToEdge {
    /// Its build, first of all.
    Server {
        /// The same as the edge's.
        server: String,
    },
    /// Whoever comes waits at the door, or no longer.
    Hold {
        /// Whether they wait.
        hold: bool,
    },
    /// Where is this computer reached now? That has what changes all the time.
    Listeners {
        /// Comes back with the answer.
        ask: u64,
        /// Nothing else can be asked.
        listeners: (),
    },
    /// Watch the records although nobody is here: somebody left and still has
    /// something on the word of one.
    Watch {
        /// Whether to.
        watch: bool,
    },
    /// Take nobody in any more, send what is left, and exit.
    Ends {
        /// What the log says of it.
        ends: String,
    },
}

/// What [`ToEdge`] can name a descriptor with. It is read by itself, because one
/// that comes with a line that is refused has to be taken all the same.
#[derive(Debug, Deserialize)]
pub struct Named {
    /// Its number.
    pub fd: Option<u64>,
}

fn may(grant: &ConnectionGrant) -> Option<Vec<String>> {
    let Authority::Scoped { granted, .. } = &grant.authority else {
        return None;
    };
    Some(granted.grants().iter().map(ToString::to_string).collect())
}

fn on_behalf_of(grant: &ConnectionGrant) -> Option<String> {
    let whose = grant.on_behalf_of()?;
    Some(crate::policy::principal_name(whose).to_owned())
}
