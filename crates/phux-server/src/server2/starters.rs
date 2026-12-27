//! The keys that start one block and nothing else, such as one that another
//! computer hands work in with.
//!
//! The owner gave such a key for what was in the block then. So while there is
//! one, only they put something else in it, and each run begins as the block
//! was made, not where the one before it ended.

use phux_core::block::{Block, BlockKey};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Apply;
use phux_protocol::wire::frame::ErrorCode;

use super::again::is_the_owner;
use super::asks::Answer;
use super::host::Server;
use super::listeners::paired;
use super::rights::{On, is_key_to};
use crate::edge2::No;
use crate::workload::{ReloadingWorkloadRegistry, tickets};

/// A key that starts a block.
#[derive(Debug)]
pub(super) enum Starter {
    /// With what `phux pair ls` calls it.
    Key(String),
    /// Who is paired can't be read now, so there may be one.
    Unread,
}

impl Starter {
    pub(super) fn of(records: &ReloadingWorkloadRegistry, block: BlockKey) -> Option<Self> {
        // Before the first is paired there is no file, and so no key.
        let enrolled = paired(records).or_else(|| records.is_missing().then(Vec::new));
        let Some(enrolled) = enrolled else {
            return Some(Self::Unread);
        };
        match tickets::starter_of(records.path(), block) {
            Ok(None) => {}
            Ok(Some(guest)) => return Some(Self::Key(guest.id)),
            Err(_) => return Some(Self::Unread),
        }
        let key = enrolled.into_iter().find(|grant| is_key_to(grant, block))?;
        Some(Self::Key(key.credential_id.unwrap_or_default()))
    }

    fn refuses(&self, block: &Block) -> No {
        let at = block.alias.0;
        let why = match self {
            Self::Key(id) => format!(
                "a key starts @{at}, so only the owner in person changes what it runs. \
                 It is {id} in `phux pair ls`"
            ),
            Self::Unread => format!(
                "it can't be read whether a key starts @{at}, so only the owner in person \
                 changes what it runs now"
            ),
        };
        No::new(ErrorCode::PermissionDenied, "a_key_starts_it", why)
    }
}

impl Server {
    /// Refuse all but the owner to bring other options to a block that a key
    /// starts.
    pub(super) fn may_bring(&self, client: u32, ask: &Apply) -> Answer {
        let wire::Op::RunAgain { block, .. } = &*ask.op else {
            return Ok(());
        };
        let brings = ask.options.as_ref().is_some_and(|all| !all.is_empty());
        let Some(one) = self.clients.get(&client).filter(|_| brings) else {
            return Ok(());
        };
        let row = self.known_to(one, BlockKey::from_bytes(*block.as_bytes()));
        // Who may not start it at all is told that, and of no key.
        let row = row.filter(|row| one.rights.on(On::Block(row)).has(Verb::Create));
        let Some(row) = row.filter(|_| !is_the_owner(one)) else {
            return Ok(());
        };
        let starter = self.registry.around().starter_of(row.key);
        starter.map_or(Ok(()), |starter| Err(starter.refuses(row)))
    }
}
