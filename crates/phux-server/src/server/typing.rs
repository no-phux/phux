//! What a client types into a view, and the size it gives it.

use phux_core::block::BlockKey;
use phux_core::{FreshKeys as _, OperationId};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Input, Resize};
use phux_protocol::v2::server::ViewRefused;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator;
use phux_resource::creator::{InputVerdict, Need};

use super::asks::{not_allowed, not_found};
use super::client::Origin;
use super::host::Server;
use super::rights::On;
use super::same;
use super::sizes::{ViewId, fits, wrong_size};
use crate::edge::No;
use crate::state::OsKeys;

impl Server {
    /// What a client typed, as the creator of the block gets it. `None`: it
    /// crossed the end of the view, or nobody misses it.
    pub(super) fn typed(
        &self,
        id: ViewId,
        input: &Input,
    ) -> Option<Result<(BlockKey, creator::Input), No>> {
        let view = self.views.all.get(&id)?;
        let Some(format) = view.input.get(usize::from(input.format)).cloned() else {
            let why = "this view takes no such input";
            return Some(Err(No::new(ErrorCode::InvalidCommand, "no_input", why)));
        };
        if let Err(no) = self.may_in(id.0, view.block, Verb::Input, "type into it") {
            return Some(Err(no));
        }
        if let Some(no) = self.held_from(view.block, id.0) {
            // The pointer and the focus are no loss, so nobody is told.
            return input.act.is_typing().then_some(Err(no));
        }
        let sent = creator::Input {
            format,
            body: input.bytes.0.clone().into(),
            act: same::act(input.act),
            operation: Some(OperationId::from_bytes(OsKeys.fresh())),
            quiet_ms: None,
            for_reader: None,
        };
        Some(Ok((view.block, sent)))
    }

    pub(super) fn input(&mut self, id: ViewId, input: &Input) {
        let (block, sent) = match self.typed(id, input) {
            None => return,
            Some(Err(no)) => return self.refuse_with(id, Some(input.seq), no),
            Some(Ok(typed)) => typed,
        };
        if input.act.is_typing() {
            if let Some(client) = self.clients.get(&id.0) {
                client.out.types_into(id.1);
            }
            self.typed_in(block, id);
        }
        self.holds_button(id, &sent);
        let waiting = match self.registry.input(block, sent) {
            Ok(waiting) => waiting,
            Err(why) => return self.refuse_input(id, input.seq, "not_taken", &why.why),
        };
        if input.act.is_typing() {
            self.typed_last(block, id.0);
        }
        let (Some(waiting), Some(host)) = (waiting, self.host()) else {
            return;
        };
        let seq = input.seq;
        tokio::task::spawn_local(async move {
            let (reason, why) = match waiting.await {
                Ok(InputVerdict::Taken) => return,
                Ok(InputVerdict::Refused { why }) => ("refused", why),
                Ok(InputVerdict::NotTaken | InputVerdict::NoReader { .. }) => {
                    ("not_taken", "there was no room for it".to_owned())
                }
                Ok(InputVerdict::Unknown) | Err(_) => {
                    let why = "nobody can tell whether it arrived";
                    ("unknown", why.to_owned())
                }
            };
            host.with(|server, _| server.refuse_input(id, seq, reason, &why));
        });
    }

    /// Say so when another client than before types into a block.
    fn typed_last(&mut self, block: BlockKey, client: u32) {
        if self.live.last_typed(block) == Some(client) {
            return;
        }
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        let typed = wire::LastTyped {
            client: one.reference().into(),
            platform: one.platform.clone(),
            remote: one.origin == Origin::Afar,
        };
        let news = self.live.typed(&self.known, block, typed.into());
        self.announce(&news);
    }

    /// What that takes in this block. Its creator says it for typing.
    pub(super) fn takes_in(&self, block: BlockKey, verb: Verb) -> Need {
        let flavor = self.registry.flavor_of(block);
        let typing = flavor.filter(|_| verb == Verb::Input);
        typing.map_or_else(|| Need::of(&[verb]), |flavor| flavor.input_need.clone())
    }

    /// Whether a client may do that in this block now, whatever it could when
    /// it opened a view of it.
    pub(super) fn may_in(
        &self,
        client: u32,
        block: BlockKey,
        verb: Verb,
        what: &str,
    ) -> Result<(), No> {
        let need = self.takes_in(block, verb);
        let (one, block) = (self.clients.get(&client), self.known.block(block));
        let (Some(one), Some(block)) = (one, block) else {
            return Err(not_found("that block"));
        };
        one.rights.check(&need, On::Block(block), what)
    }

    fn refuse_input(&self, id: ViewId, seq: u64, reason: &str, why: &str) {
        self.refuse_with(
            id,
            Some(seq),
            No::new(ErrorCode::InvalidCommand, reason, why),
        );
    }

    fn refuse_with(&self, id: ViewId, seq: Option<u64>, no: No) {
        let refused = ViewRefused {
            stream: id.1,
            input: seq,
            refusal: no.refusal,
            message: no.message,
        };
        self.say(id.0, refused);
    }

    pub(super) fn resize(&mut self, id: ViewId, resize: &Resize) {
        let Some(view) = self.views.all.get(&id) else {
            return;
        };
        let block = view.block;
        let unit = self.registry.flavor_of(block).map(|flavor| flavor.size);
        let unit = unit.filter(|_| !view.looks);
        let unit = unit.ok_or_else(|| not_allowed("say how large it is"));
        let size = same::size_of(&resize.size, resize.scale).ok_or_else(wrong_size);
        let size = unit.and_then(|unit| fits(size?, unit));
        let may = self.may_in(id.0, block, Verb::Bind, "say how large it is");
        match may.and(size) {
            Ok(size) => self.sized(block, id, size),
            Err(no) => self.refuse_with(id, None, no),
        }
    }
}
