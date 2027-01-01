//! What the edge and the server say to each other, a JSON object in each line.
//!
//! Every field is always there. Where `null` gives more than a value would, one
//! that is missing must not read as `null`: such a line is refused.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use phux_core::PrincipalId;
use phux_core::actor::PrincipalKind;
use phux_protocol::ids::ResourceKey;
use phux_protocol::scope::{EffectiveClause, ScopeGrant, Selector};
use phux_protocol::v2::host::Computer;
use phux_protocol::v2::host::one_attach::{Asked, Opened};
use phux_protocol::v2::{BlockKey, HostKey};
use phux_protocol::wire::RemoteListenerSlot;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use super::push::{Left, Push};
use crate::audit::{Entry, Transport};
use crate::auth::{ConnectionIdentity, Link};
use crate::policy::{Authority, ConnectionGrant, Revocation};

/// The most that may have been read behind a client's first message.
const MOST_HAD: usize = 64 * 1024;

/// The longest line, its end included.
pub const LONGEST: usize = 1024 * 1024;

/// Who somebody proved to be, and what they may do. It is never the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Who {
    /// The credential they came with.
    #[serde(deserialize_with = "text")]
    pub id: String,
    /// What kind of party that is.
    pub kind: PrincipalKind,
    /// Whose grant they use, if it is somebody else's.
    #[serde(rename = "for", deserialize_with = "said")]
    pub on_behalf_of: Option<String>,
    /// What the owner calls them, if anything.
    #[serde(deserialize_with = "label")]
    pub label: Option<String>,
    /// What they may do, in the words of a record.
    #[serde(deserialize_with = "scopes")]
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
    #[serde(deserialize_with = "one_thing")]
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
            label: credential
                .and_then(|credential| credential.subject.clone())
                .filter(|label| !label.is_empty()),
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
pub(super) fn said<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    field: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(field)
}

/// Some text, and not none.
fn text<'de, D: Deserializer<'de>>(field: D) -> Result<String, D::Error> {
    let text = String::deserialize(field)?;
    if text.is_empty() {
        return Err(D::Error::custom("it is empty"));
    }
    Ok(text)
}

fn label<'de, D: Deserializer<'de>>(field: D) -> Result<Option<String>, D::Error> {
    let label = Option::<String>::deserialize(field)?;
    if label.as_deref() == Some("") {
        return Err(D::Error::custom("it is empty"));
    }
    Ok(label)
}

fn one_thing<'de, D: Deserializer<'de>>(field: D) -> Result<String, D::Error> {
    let thing = String::deserialize(field)?;
    match Selector::parse(&thing) {
        Ok(Selector::Session(_) | Selector::Resource(_)) => Ok(thing),
        _ => Err(D::Error::custom("it is no one thing")),
    }
}

/// Words that a record could have.
fn scopes<'de, D: Deserializer<'de>>(field: D) -> Result<Vec<String>, D::Error> {
    let words = Vec::<String>::deserialize(field)?;
    for word in &words {
        ScopeGrant::parse(word).map_err(D::Error::custom)?;
    }
    Ok(words)
}

fn limit<'de, D: Deserializer<'de>>(field: D) -> Result<Option<Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    struct Limit(#[serde(deserialize_with = "scopes")] Vec<String>);
    Ok(Option::<Limit>::deserialize(field)?.map(|limit| limit.0))
}

/// Bytes in base64, as many as are read at once.
fn had<'de, D: Deserializer<'de>>(field: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(field)?;
    let bytes = BASE64.decode(text).map_err(D::Error::custom)?;
    if bytes.len() > MOST_HAD {
        return Err(D::Error::custom("more was read than at once"));
    }
    Ok(bytes)
}

/// A paired device, whether it is here or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paired {
    /// Its credential.
    #[serde(deserialize_with = "text")]
    pub id: String,
    /// What kind of party that is.
    pub kind: PrincipalKind,
    /// Whose grant it uses, if it is somebody else's.
    #[serde(rename = "for", deserialize_with = "said")]
    pub on_behalf_of: Option<String>,
    /// What it may do, in the words of its record.
    #[serde(deserialize_with = "scopes")]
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

/// A link to start one block, which the owner made for what is in there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Starts {
    /// What `phux pair ls` calls it.
    pub id: String,
    /// The block.
    pub block: BlockKey,
}

/// What the edge says.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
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
        #[serde(deserialize_with = "said")]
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
        #[serde(deserialize_with = "said")]
        paired: Option<Vec<Paired>>,
    },
    /// The same when asked, from the files as they are then.
    Everybody {
        /// The number of the question.
        ask: u64,
        /// Everybody with a record, whether they are let in now or not.
        #[serde(deserialize_with = "said")]
        paired: Option<Vec<Paired>>,
        /// The links to start a block, in use or not.
        #[serde(deserialize_with = "said")]
        starts: Option<Vec<Starts>>,
        /// Whether the owner's own devices come in by who they are on the
        /// tailnet. They have no record.
        tailnet_owner: bool,
        /// Why nobody can say, for a person. Then both lists are `None`.
        #[serde(deserialize_with = "said")]
        why: Option<String>,
    },
    /// What it saw, for the server's log.
    Audit {
        /// Without a time, which is the server's.
        audit: Entry,
    },
    /// Where this computer is reached, after each change and when asked.
    Listeners {
        /// The number of the question, if it was asked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<u64>,
        /// As `phux status` has them.
        listeners: Vec<RemoteListenerSlot>,
    },
    /// The descriptor of that number is here.
    Took {
        /// Its number.
        took: u64,
    },
    /// A linked computer answered.
    Reached {
        /// What it is called here.
        reached: String,
        /// Which host it is.
        host: HostKey,
    },
    /// What runs on the computers that are linked.
    Computers {
        /// The number of the question.
        ask: u64,
        /// Each of them, reached or not.
        computers: Vec<Computer>,
        /// Why nobody can say, for a person.
        #[serde(deserialize_with = "said")]
        why: Option<String>,
    },
    /// A way in for one attach is open, or not.
    Door {
        /// The number of the question.
        ask: u64,
        /// How to come in by it. It has a token, and is for who asked alone.
        #[serde(deserialize_with = "said")]
        door: Option<Opened>,
        /// Why there is none, for a person.
        #[serde(deserialize_with = "said")]
        why: Option<String>,
    },
    /// Whether what a phone wants to leave is of use.
    Grant {
        /// The number of the question.
        ask: u64,
        /// Whether it is.
        grant: bool,
        /// Why not, for a person.
        #[serde(deserialize_with = "said")]
        why: Option<String>,
    },
    /// The config was read again.
    Config {
        /// The number of the question.
        ask: u64,
        /// Whether the edge does what it says now.
        config: bool,
        /// Why not, for a person.
        #[serde(deserialize_with = "said")]
        why: Option<String>,
    },
}

/// Why somebody has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// The blocks of a host.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocks {
    /// Which host that is.
    pub host: HostKey,
    /// All that it has, with those that were closed and can still come back.
    /// `null`: they are too many for a line.
    #[serde(deserialize_with = "said")]
    pub there: Option<Vec<BlockKey>>,
}

/// A connection of the server's that goes to another computer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, try_from = "Carried")]
pub struct Carry {
    /// Its number from now on.
    pub number: u64,
    /// The number of the descriptor.
    pub fd: u64,
    /// Whose it is, as in [`ToServer::Comes`]. `None`: of a program here.
    pub guest: Option<u64>,
    /// Which computer.
    pub to: String,
    /// What the first answer is to.
    pub request: u32,
    /// What it may do there at most. `None`: the owner.
    pub within: Option<Vec<String>>,
    /// What was read behind its first message.
    pub had: Vec<u8>,
}

/// A [`Carry`] as it is read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Carried {
    carry: u64,
    fd: u64,
    #[serde(deserialize_with = "said")]
    guest: Option<std::num::NonZeroU64>,
    to: String,
    request: u32,
    #[serde(deserialize_with = "limit")]
    within: Option<Vec<String>>,
    #[serde(deserialize_with = "had")]
    had: Vec<u8>,
}

impl TryFrom<Carried> for Carry {
    type Error = &'static str;

    fn try_from(one: Carried) -> Result<Self, Self::Error> {
        if one.guest.is_some() && one.within.is_none() {
            return Err("a device is never the owner");
        }
        Ok(Self {
            number: one.carry,
            fd: one.fd,
            guest: one.guest.map(std::num::NonZeroU64::get),
            to: one.to,
            request: one.request,
            within: one.within,
            had: one.had,
        })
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
    /// A block is gone for good. The browser links to it go with it, and
    /// whoever was invited to nothing else.
    LinksEnd {
        /// Its key.
        links_end: ResourceKey,
    },
    /// A client here asked for another computer. The whole connection is the
    /// edge's from now on.
    Carry(Carry),
    /// Who is paired, here or not?
    Paired {
        /// Comes back with the answer.
        ask: u64,
        /// Nothing else can be asked.
        paired: (),
    },
    /// What runs on the computers that are linked?
    Computers {
        /// Comes back with the answer.
        ask: u64,
        /// Nothing else can be asked.
        computers: (),
    },
    /// Open a way in for one attach. Who may ask for it is up to the server.
    Door {
        /// Comes back with the answer.
        ask: u64,
        /// Where, and for how long.
        door: Asked,
    },
    /// Read the config again.
    Config {
        /// Comes back with the answer.
        ask: u64,
        /// Nothing else can be asked.
        config: (),
    },
    /// Could something be posted to what a phone wants to leave?
    Grant {
        /// Comes back with the answer.
        ask: u64,
        /// What it would leave.
        grant: Left,
    },
    /// Tell a phone that is away.
    Push {
        /// Which, and what.
        push: Push,
    },
    /// Which blocks there are, once after the greeting.
    Blocks {
        /// Whoever was invited to one that is not there has nothing left.
        blocks: Blocks,
    },
    /// Watch the records although nobody is here: somebody left and still has
    /// something on the word of one.
    Watch {
        /// Whether to.
        watch: bool,
    },
    /// The descriptor of that number is there.
    Took {
        /// Its number.
        took: u64,
    },
    /// Take nobody in any more, send what is left, and exit.
    Ends {
        /// What the log says of it.
        ends: String,
    },
}

/// Whose connection a line hands over, and the number of its descriptor. It is
/// read by itself: one that comes with a line that is refused has to be taken
/// all the same.
#[derive(Debug, Deserialize)]
pub struct Named {
    /// The connection's number.
    #[serde(alias = "comes")]
    pub carry: Option<u64>,
    /// The descriptor's.
    pub fd: Option<u64>,
}

fn may(grant: &ConnectionGrant) -> Option<Vec<String>> {
    let Authority::Scoped { effective, .. } = &grant.authority else {
        return None;
    };
    let clauses = effective.clauses().iter();
    clauses.map(one_word).collect()
}

/// `None` where two things have to hold at once: no one word says that, and one
/// of them alone would give more.
fn one_word(clause: &EffectiveClause) -> Option<String> {
    let grant = ScopeGrant {
        verbs: clause.verbs,
        selector: clause.ceiling.clone(),
        held: clause.held,
    };
    (clause.requested == clause.ceiling).then(|| grant.to_string())
}

fn on_behalf_of(grant: &ConnectionGrant) -> Option<String> {
    let whose = grant.on_behalf_of()?;
    Some(crate::policy::principal_name(whose).to_owned())
}
