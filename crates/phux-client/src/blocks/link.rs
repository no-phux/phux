//! One connection to a 2.0 server on this machine, and the session it
//! watches.

use std::io;
use std::path::Path;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_client_core::blocks::{At, Change, Heard, Mirror, Request, SessionView, Update};
use phux_core::SessionKey;
use phux_protocol::Version;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{EventSent, Failed, ToClient};
use phux_protocol::wire::frame::DetachReason;
use phux_protocol::wire::framing::{FramingError, split_frame};
use thiserror::Error;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use tokio::time::timeout;

use super::asker::Asker;
use super::only::NotOne;
use super::same::{NotTheSame, changes, read, same};

/// Why a [`Link`] is over, or a request was not done.
#[derive(Debug, Error)]
pub enum LinkError {
    /// The socket.
    #[error("the connection to the server broke: {0}")]
    Io(#[from] io::Error),
    /// Bytes that are no protocol 2.
    #[error("the server does not make sense: {0}")]
    Nonsense(String),
    /// The server hung up, and maybe said why.
    #[error("the server ended the connection{}", .0.as_ref().map_or_default(|why| format!(": {why}")))]
    Over(Option<String>),
    /// Someone made this client leave. It is not to come back by itself.
    #[error("another client asked this one to leave")]
    Dismissed,
    /// It said nothing for this long, not even that it is there.
    #[error("the server did not answer within {} s", .0.as_secs_f64())]
    Silent(Duration),
    /// It refused a request.
    #[error("{}", .0.message)]
    Refused(Box<Failed>),
    /// Words did not mean exactly one block. Nothing was asked of any.
    #[error(transparent)]
    NotOne(#[from] NotOne),
}

impl LinkError {
    /// Whether the connection is gone, which another one may mend.
    #[must_use]
    pub const fn is_lost(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Over(_))
    }
}

impl From<NotTheSame> for LinkError {
    fn from(why: NotTheSame) -> Self {
        Self::Nonsense(why.to_string())
    }
}

impl From<FramingError> for LinkError {
    fn from(why: FramingError) -> Self {
        Self::Nonsense(why.to_string())
    }
}

/// One connection to a 2.0 server on this machine, and the session it watches.
///
/// It keeps the session's records current by itself: it reads them again
/// when something was missed, and never hands on an update twice.
#[derive(Debug)]
pub struct Link {
    stream: UnixStream,
    bytes: BytesMut,
    /// What is still to be sent. It outlives a call that was dropped.
    out: BytesMut,
    /// How long a server may say nothing while a request waits.
    within: Duration,
    asked: u32,
    typed: u64,
    client: u32,
    asker: Asker,
    host: wire::HostKey,
    server: wire::InstanceId,
    protocol: Version,
    program: String,
    features: Vec<String>,
    session: Option<SessionKey>,
    mirror: Mirror,
    /// Changes of a commit that is not all here.
    gathered: Vec<Change>,
}

impl Link {
    /// Connect and say hello as `name`.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn connect(socket: &Path, name: &str) -> Result<Self, LinkError> {
        Self::new(socket).await?.greet(name).await
    }

    /// The same, with the server on `computer`, which the one on `socket` has
    /// linked.
    ///
    /// # Errors
    ///
    /// As for [`Self::connect`].
    pub async fn through(socket: &Path, computer: &str, name: &str) -> Result<Self, LinkError> {
        let mut link = Self::new(socket).await?;
        let ask = ask::To {
            request_id: 1,
            computer: computer.to_owned(),
        };
        link.send(ask).await?;
        match link.next().await? {
            ToClient::Done(_) => link.greet(name).await,
            ToClient::Failed(failed) => Err(LinkError::Refused(failed.into())),
            _ => Err(LinkError::Nonsense("no way".to_owned())),
        }
    }

    /// From now on a request fails with [`LinkError::Silent`] when the server
    /// says nothing for this long. One that is at work on something long says
    /// that it is there, and is waited for.
    #[must_use]
    pub const fn answers_within(mut self, within: Duration) -> Self {
        self.within = within;
        self
    }

    async fn new(socket: &Path) -> Result<Self, LinkError> {
        phux_config::socket::refuse_dev_on_production(socket)
            .map_err(|why| io::Error::new(io::ErrorKind::PermissionDenied, why))?;
        phux_config::socket::refuse_shared_tmp(socket)?;
        Ok(Self {
            stream: UnixStream::connect(socket).await?,
            bytes: BytesMut::new(),
            out: BytesMut::new(),
            within: Duration::MAX,
            asked: 0,
            typed: 0,
            client: 0,
            asker: Asker::Unconfirmed,
            host: wire::HostKey::from_bytes([0; 16]),
            server: wire::InstanceId::from_bytes([0; 16]),
            protocol: wire::VERSION,
            program: String::new(),
            features: Vec::new(),
            session: None,
            mirror: Mirror::new(),
            gathered: Vec::new(),
        })
    }

    async fn greet(mut self, name: &str) -> Result<Self, LinkError> {
        self.send(ask::Hello::new(name)).await?;
        match self.next().await? {
            ToClient::HelloOk(hello) => {
                self.client = hello.client;
                self.asker = Asker::new(hello.you.as_deref().map(|you| &**you));
                self.host = hello.host;
                self.server = hello.server;
                self.protocol = Version {
                    major: hello.major,
                    minor: hello.minor,
                    patch: hello.patch,
                };
                self.program = hello.program;
                self.features = hello.features.unwrap_or_default();
                Ok(self)
            }
            ToClient::Failed(failed) => Err(LinkError::Refused(failed.into())),
            _ => Err(LinkError::Nonsense("no welcome".to_owned())),
        }
    }

    /// This client's number on the server.
    #[must_use]
    pub const fn client(&self) -> u32 {
        self.client
    }

    /// Who the server knows this caller to be.
    #[must_use]
    pub const fn asker(&self) -> &Asker {
        &self.asker
    }

    /// The version of the protocol the server speaks.
    #[must_use]
    pub const fn protocol(&self) -> Version {
        self.protocol
    }

    /// The server process, which is another one after a restart or an upgrade.
    #[must_use]
    pub const fn server(&self) -> wire::InstanceId {
        self.server
    }

    /// Which build the server is, as its program says it.
    #[must_use]
    pub fn version(&self) -> &str {
        self.program.rsplit(' ').next().unwrap_or_default()
    }

    /// Whether the server says that this optional thing is on.
    pub(super) fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|has| has == feature)
    }

    /// The server's process, where the system tells.
    #[must_use]
    pub fn server_pid(&self) -> Option<i32> {
        self.stream.peer_cred().ok()?.pid()
    }

    /// The session whose records are kept, if one is.
    #[must_use]
    pub const fn watched(&self) -> Option<SessionKey> {
        self.session
    }

    /// The session's records, as far as they are here.
    #[must_use]
    pub const fn mirror(&self) -> &Mirror {
        &self.mirror
    }

    /// A block of this server, as requests name it.
    ///
    /// # Errors
    ///
    /// [`LinkError::Nonsense`], which can't happen.
    pub fn block(&self, block: phux_core::block::BlockKey) -> Result<wire::BlockRef, LinkError> {
        Ok(wire::BlockRef {
            host: self.host,
            block: same(&block)?,
        })
    }

    /// Send a message.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn send(&mut self, message: impl Into<FromClient>) -> Result<(), LinkError> {
        self.queue(message)?;
        self.flush().await
    }

    /// Put a message behind those that are still to be sent.
    fn queue(&mut self, message: impl Into<FromClient>) -> Result<(), LinkError> {
        let mut out = BytesMut::new();
        let written = message.into().encode(&mut out);
        written.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        self.out.extend_from_slice(&out);
        Ok(())
    }

    async fn flush(&mut self) -> Result<(), LinkError> {
        while !self.out.is_empty() {
            // It takes from `out` only what was written.
            let writes = self.stream.write_buf(&mut self.out);
            let written = timeout(self.within, writes).await;
            if written.map_err(|_| LinkError::Silent(self.within))?? == 0 {
                return Err(LinkError::Over(None));
            }
        }
        Ok(())
    }

    /// A number for the next request.
    pub const fn number(&mut self) -> u32 {
        self.asked += 1;
        self.asked
    }

    /// Put input into a view. `format` is its place in what the view takes.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn input(
        &mut self,
        stream: phux_protocol::ids::StreamId,
        act: ask::Act,
        format: u16,
        bytes: Bytes,
    ) -> Result<(), LinkError> {
        self.typed += 1;
        let input = ask::Input {
            stream,
            seq: self.typed,
            act,
            format,
            bytes: wire::Data(bytes),
        };
        self.send(input).await
    }

    /// The next message, after the records took what it says of them. A call
    /// that is dropped loses nothing: the next one goes on from there.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. The link is over then.
    pub async fn next(&mut self) -> Result<ToClient, LinkError> {
        // From here to the end nothing waits once a message is taken.
        self.flush().await?;
        let frame = loop {
            if let Some(frame) = split_frame(&mut self.bytes)? {
                break frame.freeze();
            }
            if self.stream.read_buf(&mut self.bytes).await? == 0 {
                return Err(LinkError::Over(None));
            }
        };
        let message = wire::FromServer::decode(&frame);
        let message = message.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        let wire::FromServer::Client(message) = message else {
            return Err(LinkError::Nonsense("that is for creators".to_owned()));
        };
        match &message {
            ToClient::Detached(bye) if bye.reason == Some(DetachReason::Requested as u8) => {
                return Err(LinkError::Dismissed);
            }
            ToClient::Detached(bye) => return Err(LinkError::Over(bye.message.clone())),
            ToClient::SessionViewed(viewed) => {
                let view = viewed.view.read();
                let view = view.map_err(|why| LinkError::Nonsense(why.to_string()))?;
                let heard = self.mirror.read(read(&view)?);
                self.read_again_if(heard)?;
            }
            ToClient::EventSent(event) => self.event(event)?,
            _ => {}
        }
        Ok(message)
    }

    /// The next message, for a request that waits. See [`Self::answers_within`].
    pub(super) async fn next_in_time(&mut self) -> Result<ToClient, LinkError> {
        // How long the question is that waits to be sent, once it was asked.
        let mut ping = 0;
        loop {
            let before = (self.out.len(), self.bytes.len());
            if let Ok(message) = timeout(self.within / 2, self.next()).await {
                return message;
            }
            // A long message that is still on its way is an answer too, but not
            // that the question went out.
            if self.bytes.len() != before.1 || self.out.len() + ping < before.0 {
                continue;
            }
            if ping > 0 {
                return Err(LinkError::Silent(self.within));
            }
            self.queue(ask::Ping { nonce: 0 })?;
            ping = self.out.len() - before.0;
        }
    }

    fn event(&mut self, event: &EventSent) -> Result<(), LinkError> {
        let on = event.session.as_ref().map(same::<SessionKey>).transpose()?;
        if on.is_none() || on != self.session {
            return Ok(());
        }
        let change = event.event.change.known();
        let told = change.map_or_else(|| vec![Change::Unknown], changes);
        self.gathered.extend(told);
        if event.more == Some(true) {
            return Ok(());
        }
        let changes = std::mem::take(&mut self.gathered);
        // Before the first read there is nothing to change, and the read is
        // of later than this.
        let Some(server) = self.mirror.view().map(SessionView::server) else {
            return Ok(());
        };
        let at = event
            .view
            .map(At::View)
            .or_else(|| event.live.map(At::Live));
        let heard = match at {
            Some(at) => self.mirror.update(Update {
                server,
                at,
                changes,
            }),
            None => self.mirror.missed(),
        };
        self.read_again_if(heard)
    }

    fn read_again_if(&mut self, heard: Heard) -> Result<(), LinkError> {
        if heard == Heard::ReadAgain {
            self.read_session()?;
        }
        Ok(())
    }

    fn read_session(&mut self) -> Result<(), LinkError> {
        let Some(session) = self.session else {
            return Ok(());
        };
        let read = ask::SessionRead {
            request_id: self.number(),
            caller: None,
            session: same(&session)?,
            host: None,
            name: None,
            asked_by: None,
        };
        self.queue(read)
    }

    /// Watch a session from now on, and wait for its records.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn watch(&mut self, session: SessionKey) -> Result<(), LinkError> {
        self.session = Some(session);
        self.mirror = Mirror::new();
        self.gathered.clear();
        let on = wire::SessionOn {
            host: self.host,
            session: same(&session)?,
        };
        let request_id = self.number();
        // First listen, then read: nothing falls in between.
        let subscribe = ask::Subscribe {
            request_id,
            caller: None,
            to: Box::new(wire::Subscription {
                sessions: vec![on],
                ..wire::Subscription::default()
            }),
            asked_by: None,
        };
        self.send(subscribe).await?;
        self.read_session()?;
        while self.mirror.view().is_none() {
            if let ToClient::Failed(failed) = self.next_in_time().await? {
                return Err(LinkError::Refused(failed.into()));
            }
        }
        Ok(())
    }

    /// Ask for a change. The number is that of the request its answer names,
    /// `APPLIED` or `FAILED`.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn ask(&mut self, request: &Request) -> Result<u32, LinkError> {
        let operation = wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes());
        self.ask_as(operation, request).await
    }

    async fn ask_as(
        &mut self,
        operation: wire::OperationId,
        request: &Request,
    ) -> Result<u32, LinkError> {
        let options: Vec<_> = request
            .options()
            .iter()
            .map(|options| wire::Opaque::new(&options.format, options.bytes.clone()))
            .collect();
        let request_id = self.number();
        let apply = ask::Apply {
            request_id,
            caller: None,
            operation,
            op: Box::new(same(request.op())?),
            options: (!options.is_empty()).then_some(options),
            asked_by: None,
        };
        self.send(apply).await?;
        Ok(request_id)
    }

    /// Ask for a change and wait until it is done. What comes meanwhile is
    /// only kept if it is about the session's records, so do it before views
    /// are open.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn done(&mut self, request: &Request) -> Result<wire::Applied, LinkError> {
        let request_id = self.ask(request).await?;
        self.applied(request_id).await
    }

    /// [`Self::done`], for a request that has a name. Asked again with the same
    /// one, it is not done twice.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn done_as(
        &mut self,
        operation: wire::OperationId,
        request: &Request,
    ) -> Result<wire::Applied, LinkError> {
        let request_id = self.ask_as(operation, request).await?;
        self.applied(request_id).await
    }

    pub(super) async fn applied(&mut self, request_id: u32) -> Result<wire::Applied, LinkError> {
        let answer = self.answer(request_id, |message| match message {
            ToClient::AppliedOk(done) if done.request_id == request_id => Some(*done.applied),
            _ => None,
        });
        answer.await
    }
}

#[cfg(test)]
pub(super) mod tests;
