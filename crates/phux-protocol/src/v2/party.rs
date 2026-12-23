//! Who opened a block and whose work it does. Neither one grants
//! permission, and neither one ties lifetimes together: closing a block
//! never closes what it started.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::{BlockRef, HostKey};
use super::names::{CreatorName, ExternalId};
use super::open::{Kept, Open};

/// A party, how sure phux is of it, and the name it had then.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Attribution {
    /// Who.
    pub party: Open<Party>,
    /// How phux knows.
    pub evidence: Open<Evidence>,
    /// The name at that moment, so it still reads well after they are gone.
    pub label: Option<String>,
}

/// An authenticated identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalId {
    /// The user the server runs as.
    Owner,
    /// A registered agent, device or automation credential, by name.
    Credential(String),
    /// The server itself.
    System,
}

/// Someone who can open a block or be worked for.
///
/// Every list in here may grow, the ones inside a choice too: an older build
/// keeps what it does not know and refuses only a damaged known value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Party {
    /// The owner, a paired device, or an automation key.
    Principal(Open<PrincipalId>),
    /// Another block, on this host or another. It may be gone.
    Block(BlockRef),
    /// Someone only the creator can name: a person signed in to its own
    /// service, a webhook.
    Outside {
        /// The creator that names them.
        creator: CreatorName,
        /// Its id for them.
        id: ExternalId,
        /// What they are.
        kind: Open<OutsideKind>,
    },
    /// Not known. A real value, not a missing one.
    Unknown,
}

/// What a [`Party::Outside`] party is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutsideKind {
    /// A person.
    Person,
    /// An agent.
    Agent,
    /// Any other program.
    Program,
}

/// A party as a request names it. It carries no evidence, because no sender
/// can give any: what is stored says what phux knows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    /// Who.
    pub party: Party,
    /// Their name as people know it. Used only from a block's own creator;
    /// for anyone else phux uses the name it knows.
    #[serde(default)]
    pub label: Option<String>,
}

/// Whose work a block is to do, as a request says it. What is stored is
/// [`ActsFor`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The sender does not say.
    #[default]
    Unknown,
    /// One party's.
    One(Claim),
    /// Several people or agents direct it.
    Shared,
}

/// Whose work a block is doing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActsFor {
    /// Nobody said.
    Unknown,
    /// One party.
    One(Box<Kept<Attribution>>),
    /// Several people or agents direct it. Each message carries its own
    /// sender; the block names none.
    Shared,
}

/// Who may see that a block exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// The owner's own local clients and paired devices.
    OwnerOnly,
    /// Whoever their grant allows, linked hosts included.
    Granted,
}

/// How phux knows who a party is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// The caller presented an identity this server issued, or connected
    /// with its own credential.
    Issued,
    /// The caller runs in the same OS process session as the block's
    /// program. Enough to place things beside it, not to sign as it.
    SameSession,
    /// A creator said so about its own blocks.
    Vouched {
        /// The creator.
        by: CreatorName,
    },
    /// Another host said so about a request it passed on. Shown, never used
    /// for permission.
    Relayed {
        /// The host.
        by: HostKey,
    },
    /// Read from a 1.x record that was never checked.
    Imported,
    /// Someone claimed it and it could not be confirmed.
    Unconfirmed,
}
