//! What a client types into a view, and the size it gives it.

use phux_core::block::BlockKey;
use phux_core::{FreshKeys as _, OperationId};
use phux_protocol::v2::client::{Input, Resize};
use phux_protocol::v2::server::ViewRefused;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator;
use phux_resource::creator::InputVerdict;

use super::host::Server;
use super::same;
use super::sizes::ViewId;
use super::sizes::fits;
use crate::edge2::No;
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
        };
        Some(Ok((view.block, sent)))
    }

    pub(super) fn input(&mut self, id: ViewId, input: &Input) {
        let (block, sent) = match self.typed(id, input) {
            None => return,
            Some(Err(no)) => return self.refuse_with(id, input.seq, no),
            Some(Ok(typed)) => typed,
        };
        if input.act.is_typing() {
            self.typed_in(block, id);
        }
        let waiting = match self.registry.input(block, sent) {
            Ok(waiting) => waiting,
            Err(why) => return self.refuse_input(id, input.seq, "not_taken", &why.why),
        };
        let (Some(waiting), Some(host)) = (waiting, self.host()) else {
            return;
        };
        let seq = input.seq;
        tokio::task::spawn_local(async move {
            let (reason, why) = match waiting.await {
                Ok(InputVerdict::Taken) => return,
                Ok(InputVerdict::Refused { why }) => ("refused", why),
                Ok(InputVerdict::NotTaken) => ("not_taken", "there was no room for it".to_owned()),
                Ok(InputVerdict::Unknown) | Err(_) => {
                    let why = "nobody can tell whether it arrived";
                    ("unknown", why.to_owned())
                }
            };
            host.with(|server, _| server.refuse_input(id, seq, reason, &why));
        });
    }

    fn refuse_input(&self, id: ViewId, seq: u64, reason: &str, why: &str) {
        self.refuse_with(id, seq, No::new(ErrorCode::InvalidCommand, reason, why));
    }

    fn refuse_with(&self, id: ViewId, seq: u64, no: No) {
        let refused = ViewRefused {
            stream: id.1,
            input: Some(seq),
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
        let size = unit.filter(|_| !view.looks);
        let size = size.zip(same::size_of(&resize.size));
        let size = size.and_then(|(unit, size)| fits(size, unit).ok());
        if let Some(size) = size {
            self.sized(block, id, size);
        } else {
            let no = No::new(
                ErrorCode::InvalidCommand,
                "wrong_size",
                "that is no size for it",
            );
            let refused = ViewRefused {
                stream: id.1,
                input: None,
                refusal: no.refusal,
                message: no.message,
            };
            self.say(id.0, refused);
        }
    }
}
