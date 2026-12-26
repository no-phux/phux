//! What a command asks a [`Link`]: a question, and the answer to it.

use phux_protocol::approvals::Approval;
use phux_protocol::ids::ApprovalId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::host::{
    APPROVALS, APPROVE, ApprovalsAnswer, ApprovalsAsked, ApproveAsked, FILE, FileAsked, JSON, PUT,
    PUT_PIECE, Put, REPLY, put_bytes, read_piece, read_reply,
};
use phux_protocol::v2::server::{Failed, Failure, ToClient};
use phux_protocol::v2::words::Phrase;
use phux_protocol::wire::frame::{
    CommandResult, CommandValue, ErrorCode, FileChunk, FileUploadAck, FrameKind,
    TYPE_COMMAND_RESULT,
};

use super::link::{Link, LinkError};

/// One value kept for a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRow {
    /// Its key.
    pub key: String,
    /// The bytes. A key that is not there is left out of the list.
    pub value: Option<Vec<u8>>,
    /// Its revision.
    pub revision: Option<u64>,
}

/// Input for a block that the sender does not watch.
#[derive(Debug, Clone)]
pub struct Sending {
    /// Names it. Sent again with the same one, nothing goes in twice.
    pub operation: wire::OperationId,
    /// The block.
    pub block: wire::BlockRef,
    /// Who or what typed it.
    pub act: ask::Act,
    /// The input, in a format the block takes.
    pub input: wire::Opaque,
    /// Only if nobody typed there for this long.
    pub quiet_ms: Option<u32>,
}

fn json(ask: &impl serde::Serialize) -> Result<wire::Opaque, LinkError> {
    let bytes = serde_json::to_vec(ask).map_err(|why| LinkError::Nonsense(why.to_string()))?;
    Ok(wire::Opaque::new(JSON, bytes))
}

impl Link {
    /// The answer to a request, which `take` knows by its number. What comes
    /// before it is only kept if it is about the session's records, so ask
    /// before views are open.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. After [`LinkError::Refused`] the link still works.
    pub async fn answer<T>(
        &mut self,
        request: u32,
        take: impl Fn(ToClient) -> Option<T>,
    ) -> Result<T, LinkError> {
        loop {
            match self.next().await? {
                ToClient::Failed(failed) if failed.request_id == Some(request) => {
                    return Err(LinkError::Refused(failed.into()));
                }
                message => {
                    if let Some(answer) = take(message) {
                        return Ok(answer);
                    }
                }
            }
        }
    }

    /// Every session of the host, and who is connected.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn host(&mut self) -> Result<wire::HostView, LinkError> {
        let request_id = self.number();
        let read = ask::HostRead {
            request_id,
            caller: None,
            asked_by: None,
        };
        self.send(read).await?;
        let mut whole: Option<wire::HostView> = None;
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::HostViewed(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            let view = *part.view;
            let whole = match &mut whole {
                None => whole.insert(view),
                Some(whole) => {
                    whole.sessions.extend(view.sessions);
                    whole.hosts.extend(view.hosts);
                    whole.clients.extend(view.clients);
                    whole.owed.extend(view.owed);
                    whole.stops.extend(view.stops);
                    whole
                }
            };
            if part.more != Some(true) {
                return Ok(whole.clone());
            }
        }
    }

    /// The blocks of a session as they are now, from the server and not from
    /// the mirror.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn blocks_of(
        &mut self,
        session: wire::SessionKey,
    ) -> Result<Vec<wire::BlockView>, LinkError> {
        let request_id = self.number();
        let read = ask::SessionRead {
            request_id,
            caller: None,
            session,
            host: None,
            asked_by: None,
        };
        self.send(read).await?;
        let mut blocks = Vec::new();
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::SessionViewed(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            blocks.extend(part.view.blocks);
            if part.more != Some(true) {
                return Ok(blocks);
            }
        }
    }

    /// Every block that words could mean now. Give them to
    /// [`only_one`](super::only_one).
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn resolve(
        &mut self,
        said: &Phrase,
    ) -> Result<Vec<wire::Kept<wire::Match>>, LinkError> {
        let of = match &said.of {
            None => None,
            Some(of) => {
                let from = Phrase {
                    target: of.clone(),
                    of: None,
                };
                let found = Box::pin(self.resolve(&from)).await?;
                let one = super::only_one(&from, &found);
                Some(one.map_err(LinkError::NotOne)?.block)
            }
        };
        let request_id = self.number();
        let words = said.target.to_string();
        let resolve = ask::Resolve {
            request_id,
            caller: None,
            words,
            of,
            asked_by: None,
        };
        self.send(resolve).await?;
        let mut found = Vec::new();
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::Resolved(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            found.extend(part.matches.blocks);
            if part.more != Some(true) {
                return Ok(found);
            }
        }
    }

    /// What an earlier request of this caller did. `None`: the server knows of
    /// none by that name.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn became(
        &mut self,
        operation: wire::OperationId,
    ) -> Result<Option<wire::Applied>, LinkError> {
        let request_id = self.number();
        let read = ask::ReceiptRead {
            request_id,
            caller: None,
            operation,
            asked_by: None,
        };
        self.send(read).await?;
        match self.applied(request_id).await {
            Ok(applied) => Ok(Some(applied)),
            Err(LinkError::Refused(why)) if why.code == ErrorCode::NotFound => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// Make other clients leave: those that show the session, or all.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn detach_others(
        &mut self,
        session: Option<wire::SessionKey>,
    ) -> Result<(), LinkError> {
        let request_id = self.number();
        let detach = ask::DetachClients {
            request_id,
            caller: None,
            session,
            asked_by: None,
        };
        self.send(detach).await?;
        self.finished(request_id).await
    }

    /// Ask a block for something it declares to only read.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn read_block(
        &mut self,
        block: wire::BlockRef,
        method: &str,
        args: wire::Opaque,
    ) -> Result<wire::Opaque, LinkError> {
        self.read_from(wire::Target::Block(block), method, args)
            .await
    }

    /// Ask the machine that the server runs on, with JSON for JSON.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn read_host(
        &mut self,
        method: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, LinkError> {
        let args = wire::Opaque::new(JSON, args.to_string());
        let answer = self.read_from(wire::Target::Host, method, args).await?;
        serde_json::from_slice(&answer.bytes).map_err(|why| LinkError::Nonsense(why.to_string()))
    }

    /// Have that machine do something, with JSON for JSON.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn call_host(
        &mut self,
        method: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, LinkError> {
        let args = wire::Opaque::new(JSON, args.to_string());
        let answer = self.call(wire::Target::Host, method, args, false).await?;
        serde_json::from_slice(&answer.bytes).map_err(|why| LinkError::Nonsense(why.to_string()))
    }

    /// One piece of a file on that machine.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn read_file(&mut self, asked: &FileAsked) -> Result<FileChunk, LinkError> {
        let args = serde_json::json!(asked).to_string();
        let args = wire::Opaque::new(JSON, args);
        let answer = self.read_from(wire::Target::Host, FILE, args).await?;
        read_piece(&answer.bytes).map_err(LinkError::Nonsense)
    }

    /// One piece of a file for the machine. The answer names the next offset,
    /// and the path once the last piece's digest matches.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. A refusal is what 1.x says.
    pub async fn put_file(&mut self, put: &Put) -> Result<FileUploadAck, LinkError> {
        let args = wire::Opaque::new(PUT_PIECE, put_bytes(put));
        let answer = self.call(wire::Target::Host, PUT, args, false).await?;
        upload_ack(&answer)
    }

    async fn read_from(
        &mut self,
        to: wire::Target,
        method: &str,
        args: wire::Opaque,
    ) -> Result<wire::Opaque, LinkError> {
        let request_id = self.number();
        let read = ask::BlockRead {
            request_id,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args,
            asked_by: None,
        };
        self.send(read).await?;
        self.result(request_id).await
    }

    async fn result(&mut self, request_id: u32) -> Result<wire::Opaque, LinkError> {
        let answer = self.answer(request_id, |message| match message {
            ToClient::BlockResult(answer) if answer.request_id == request_id => Some(answer.result),
            _ => None,
        });
        answer.await
    }

    /// Have a block do something it declares.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn call_block(
        &mut self,
        block: wire::BlockRef,
        method: &str,
        args: wire::Opaque,
        confirm: bool,
    ) -> Result<wire::Opaque, LinkError> {
        let to = wire::Target::Block(block);
        self.call(to, method, args, confirm).await
    }

    /// The same as an operation that has a name, so that it is not done twice
    /// when it is asked again, also of the server that takes this one's place.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn call_block_as(
        &mut self,
        operation: wire::OperationId,
        block: wire::BlockRef,
        method: &str,
        args: wire::Opaque,
    ) -> Result<wire::Opaque, LinkError> {
        let to = wire::Target::Block(block);
        self.call_as(operation, to, method, args, false).await
    }

    /// Have a block, a creator or the server's machine do something.
    pub(super) async fn call(
        &mut self,
        to: wire::Target,
        method: &str,
        args: wire::Opaque,
        confirm: bool,
    ) -> Result<wire::Opaque, LinkError> {
        let operation = wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes());
        self.call_as(operation, to, method, args, confirm).await
    }

    async fn call_as(
        &mut self,
        operation: wire::OperationId,
        to: wire::Target,
        method: &str,
        args: wire::Opaque,
        confirm: bool,
    ) -> Result<wire::Opaque, LinkError> {
        let request_id = self.number();
        let call = ask::BlockCall {
            request_id,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args,
            operation,
            confirm: confirm.then_some(true),
            within_ms: None,
            asked_by: None,
        };
        self.send(call).await?;
        self.result(request_id).await
    }

    /// What waits until the owner approves it, the oldest first.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn approvals(&mut self) -> Result<Vec<Approval>, LinkError> {
        let args = json(&ApprovalsAsked::default())?;
        let host = wire::Target::Host;
        let answer = self.read_from(host, APPROVALS, args).await?;
        let answer: ApprovalsAnswer = serde_json::from_slice(&answer.bytes)
            .map_err(|why| LinkError::Nonsense(why.to_string()))?;
        Ok(answer.approvals)
    }

    /// Say yes or no to one of them.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. It is refused when nothing waits under that id any more.
    pub async fn approve(&mut self, id: ApprovalId, approve: bool) -> Result<(), LinkError> {
        let id = id.to_string();
        let args = json(&ApproveAsked { id, approve })?;
        self.call(wire::Target::Host, APPROVE, args, false).await?;
        Ok(())
    }

    /// Put input into a block, and wait until it is there.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn send_input(&mut self, sending: &Sending) -> Result<(), LinkError> {
        let request_id = self.number();
        let input = ask::SendInput {
            request_id,
            caller: None,
            operation: sending.operation,
            block: sending.block,
            act: sending.act,
            input: sending.input.clone(),
            quiet_ms: sending.quiet_ms,
            asked_by: None,
        };
        self.send(input).await?;
        self.finished(request_id).await
    }

    /// What a flavor name means here. `name` is a flavor, or `plugin/name`.
    /// Absent: every flavor. `creator` keeps only that one's.
    ///
    /// The options of each come back beside it, in the same order. Parts are
    /// gathered until one comes without `more`, as [`Self::host`] does.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn flavors(
        &mut self,
        name: Option<&str>,
        creator: Option<&wire::CreatorName>,
    ) -> Result<Vec<(wire::Kept<wire::FlavorLine>, wire::Opaque)>, LinkError> {
        let request_id = self.number();
        let read = ask::FlavorsRead {
            request_id,
            caller: None,
            name: name.map(str::to_owned),
            creator: creator.cloned(),
            host: None,
            asked_by: None,
        };
        self.send(read).await?;
        let mut found = Vec::new();
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::Flavors(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            if part.matches.flavors.len() != part.options.len() {
                let why = "the options are not in the same order as the flavors";
                return Err(LinkError::Nonsense(why.to_owned()));
            }
            found.extend(part.matches.flavors.into_iter().zip(part.options));
            if part.more != Some(true) {
                return Ok(found);
            }
        }
    }

    /// What can make blocks, including a creator that is down.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn creators(&mut self) -> Result<Vec<wire::Kept<wire::CreatorLine>>, LinkError> {
        let request_id = self.number();
        let read = ask::CreatorsRead {
            request_id,
            caller: None,
            asked_by: None,
        };
        self.send(read).await?;
        let mut found = Vec::new();
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::Creators(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            found.extend(part.list.creators);
            if part.more != Some(true) {
                return Ok(found);
            }
        }
    }

    /// Values kept for a plugin under `at`, one key or every key that starts
    /// with it. A change is told as [`wire::Change::Data`], without the value.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn data_read(
        &mut self,
        at: wire::DataAt,
        key: &str,
        prefix: bool,
    ) -> Result<Vec<DataRow>, LinkError> {
        let request_id = self.number();
        let read = ask::DataRead {
            request_id,
            caller: None,
            at: Box::new(at),
            key: key.to_owned(),
            prefix: prefix.then_some(true),
            asked_by: None,
        };
        self.send(read).await?;
        let mut rows = Vec::new();
        loop {
            let part = self.answer(request_id, |message| match message {
                ToClient::DataValue(part) if part.request_id == request_id => Some(part),
                _ => None,
            });
            let part = part.await?;
            if let Some(key) = part.key {
                rows.push(DataRow {
                    key,
                    value: part.value.map(|data| data.0.to_vec()),
                    revision: part.revision,
                });
            }
            if part.more != Some(true) {
                return Ok(rows);
            }
        }
    }

    /// Keep a value for a plugin, or remove it when `value` is absent.
    /// `expected` of 0 is a key that is not there.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn data_write(
        &mut self,
        at: wire::DataAt,
        key: &str,
        value: Option<&[u8]>,
        expected: Option<u64>,
    ) -> Result<(), LinkError> {
        let request_id = self.number();
        let write = ask::DataWrite {
            request_id,
            caller: None,
            at: Box::new(at),
            key: key.to_owned(),
            value: value.map(|bytes| wire::Data(bytes::Bytes::copy_from_slice(bytes))),
            expected,
            asked_by: None,
        };
        self.send(write).await?;
        self.finished(request_id).await
    }

    /// Wait for the `DONE` of a request.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn finished(&mut self, request: u32) -> Result<(), LinkError> {
        let is_it = |message| match message {
            ToClient::Done(done) if done.request_id == request => Some(()),
            _ => None,
        };
        self.answer(request, is_it).await
    }
}

fn upload_ack(answer: &wire::Opaque) -> Result<FileUploadAck, LinkError> {
    if answer.format.as_str() != REPLY {
        return Err(LinkError::Nonsense(format!("{PUT} answers in {REPLY}")));
    }
    let message = read_reply(TYPE_COMMAND_RESULT, &answer.bytes).map_err(LinkError::Nonsense)?;
    let FrameKind::CommandResult { result, .. } = message else {
        return Err(LinkError::Nonsense(
            "that is not an upload answer".to_owned(),
        ));
    };
    match result {
        CommandResult::OkWith(CommandValue::FileUpload(ack)) => Ok(ack),
        CommandResult::Error { code, message } => Err(LinkError::Refused(Box::new(Failed {
            request_id: None,
            code,
            message,
            refusal: None,
            outcome: Some(Failure::Refused),
            operation: None,
        }))),
        _ => Err(LinkError::Nonsense(
            "that is not an upload answer".to_owned(),
        )),
    }
}
