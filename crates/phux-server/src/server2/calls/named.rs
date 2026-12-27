//! The other block that the arguments of a method name, where it declares one.

use phux_core::block::{BlockKey, Opaque};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::BlockCall;
use phux_resource::creator::{MethodSpec, NamedBlock};

use super::super::asks::not_found;
use super::super::client::Client;
use super::super::host::Server;
use super::super::rights::On;
use super::failed;
use crate::edge2::No;

pub(super) fn opaque(value: &wire::Opaque) -> Opaque {
    Opaque {
        format: value.format.as_str().into(),
        bytes: value.bytes.clone(),
    }
}

impl Server {
    /// The block that the arguments name, if this client may do there what the
    /// method declares.
    pub(super) fn named_by(
        &self,
        one: &Client,
        spec: &MethodSpec,
        args: &Opaque,
    ) -> Result<Option<NamedBlock>, No> {
        let Some(names) = &spec.names else {
            return Ok(None);
        };
        let key = names.read(args).map_err(|why| failed(why.into()))?;
        let block = self.known.block(key);
        let block = block.filter(|block| one.viewer().sees_row(block));
        let block = block.ok_or_else(|| not_found("that block"))?;
        let what = format!("use {} with that block", spec.name);
        one.rights.check(&names.need, On::Block(block), &what)?;
        Ok(Some(NamedBlock {
            block: key,
            alias: block.alias,
        }))
    }

    /// The same for a call that waits for the owner.
    pub(in crate::server2) fn named_in(
        &self,
        one: &Client,
        ask: &BlockCall,
    ) -> Result<Option<BlockKey>, No> {
        let whose = self.whose(one, &ask.to)?;
        let spec = self.method_of(&whose, &ask.method)?;
        let named = self.named_by(one, spec, &opaque(&ask.args))?;
        Ok(named.map(|named| named.block))
    }
}
