//! What a person or a hook said of the agent in a block, beside its name.
//!
//! The name is the block's own. The rest is a value of the block, so it is of
//! any kind of block, stays over a restart and goes when the block does.

use phux_client::agent_meta::{AgentAttention, AgentRecord};
use phux_client::blocks::{LinkError, same};
use phux_core::block::BlockKey;
use phux_protocol::v2::DataAt;
use serde::{Deserialize, Serialize};

use super::{Refusal, Two};

/// The name of the value.
const KEY: &str = "agent";

/// See the [module](self).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Declared {
    /// What it was called. The block has this name too, unless a person had
    /// named it, or has since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) attention: Option<AgentAttention>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) session: Option<String>,
}

impl Declared {
    /// Goes before what was found out.
    pub(super) fn tell(self, record: &mut AgentRecord) {
        if let Some(name) = self.name {
            record.name = name;
        }
        record.kind = self.kind.or_else(|| record.kind.take());
        record.attention = self.attention.or(record.attention);
        record.session = self.session.or_else(|| record.session.take());
    }
}

impl Two {
    /// What was said of the agent in `key`. Nothing when that can't be read
    /// here: another program may have kept something of its own there.
    pub(super) async fn said_of(&mut self, key: BlockKey) -> Result<Option<Declared>, Refusal> {
        let at = DataAt::Block(same(&key).map_err(LinkError::from)?);
        let rows = self.link.data_read(at, KEY, false).await?;
        let value = rows.into_iter().next().and_then(|row| row.value);
        Ok(value.and_then(|value| serde_json::from_slice(&value).ok()))
    }

    pub(super) async fn declare(
        &mut self,
        key: BlockKey,
        declared: Option<&Declared>,
    ) -> Result<(), Refusal> {
        let at = DataAt::Block(same(&key).map_err(LinkError::from)?);
        let value = declared.map(serde_json::to_vec).transpose();
        let value = value.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        let write = self.link.data_write(at, KEY, value.as_deref(), None);
        Ok(write.await?)
    }
}
