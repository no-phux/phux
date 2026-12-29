//! The connection of a script, and the session that it read last.

use std::io::ErrorKind::{ConnectionRefused, NotFound};
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, NotOne, only_one, same};
use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{BlockKey, TabKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::Phrase;
use phux_protocol::wire::frame::ErrorCode;

use super::ids;
use super::view::Whole;
use crate::host::{ApiError, Args};
use crate::rex::args;

/// How long a server has for its welcome.
const WELCOME: Duration = Duration::from_secs(5);

/// How a call names its session.
#[derive(Debug, Clone, Copy)]
pub(super) enum Which<'a> {
    /// By its id or name.
    Named(&'a str),
    /// As the one that holds this block.
    Holding(&'a str),
}

impl<'a> Which<'a> {
    /// What `session_id` says, else `block_id`.
    pub(super) fn of(args: &'a Args) -> Result<Self, ApiError> {
        let session = args::optional(args, "session_id")?;
        let block = args::optional(args, "block_id")?;
        let holding = || block.map(Self::Holding);
        let which = session.map(Self::Named).or_else(holding);
        which.ok_or_else(|| ApiError::bad_request("session_id is required"))
    }
}

/// A connection that is made on first use, and again after it broke.
#[derive(Debug)]
pub(super) struct Line {
    socket: PathBuf,
    link: Option<Link>,
    /// The block that has the keyboard of the client which came last to the
    /// session that was read last.
    shown: Option<BlockKey>,
}

impl Line {
    pub(super) const fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            link: None,
            shown: None,
        }
    }

    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    pub(super) async fn link(&mut self) -> Result<&mut Link, ApiError> {
        if self.link.is_none() {
            let link = Link::connect(&self.socket, "phux-lua");
            let link = tokio::time::timeout(WELCOME, link).await;
            let link = link.map_err(|_| internal("phux server: it says nothing"))?;
            self.link = Some(link.map_err(|why| refused(&why))?);
        }
        self.link.as_mut().ok_or_else(|| internal("no connection"))
    }

    /// The answer, and no link any more once that is no good.
    pub(super) fn settle<T>(&mut self, answer: Result<T, LinkError>) -> Result<T, ApiError> {
        answer.map_err(|why| {
            if !matches!(why, LinkError::Refused(_) | LinkError::NotOne(_)) {
                self.link = None;
            }
            refused(&why)
        })
    }

    /// The host. A read is safe to repeat, so a link that broke since the last
    /// call is made again once.
    pub(super) async fn host(&mut self) -> Result<wire::HostView, ApiError> {
        match self.read_host().await {
            Err(_) if self.link.is_none() => self.read_host().await,
            answer => answer,
        }
    }

    async fn read_host(&mut self) -> Result<wire::HostView, ApiError> {
        let answer = self.link().await?.host().await;
        self.settle(answer)
    }

    /// Read the session that a call names.
    pub(super) async fn watch(&mut self, which: Which<'_>) -> Result<SessionKey, ApiError> {
        let host = self.host().await?;
        let key = match which {
            Which::Named(query) => find(&host, query)?.key,
            Which::Holding(block) => self.holder_of(block).await?,
        };
        let key = core(&key)?;
        self.watch_key(key).await?;
        self.shown = last_shown(&host, key);
        Ok(key)
    }

    pub(super) async fn watch_key(&mut self, key: SessionKey) -> Result<(), ApiError> {
        let watched = self.link().await?.watch(key).await;
        self.settle(watched)
    }

    /// The session that was read last.
    pub(super) fn whole(&self) -> Result<Whole<'_>, ApiError> {
        let view = self.link.as_ref().and_then(|link| link.mirror().view());
        let gone = || ApiError::new("session_not_found", "the session has just gone");
        Ok(Whole::new(view.ok_or_else(gone)?, self.shown))
    }

    /// The session that holds the block which `id` names.
    async fn holder_of(&mut self, id: &str) -> Result<wire::SessionKey, ApiError> {
        let at = format!("@{}", ids::parse_block(id)?.0);
        let said = Phrase::read(&at, None);
        let said = said.map_err(|why| ApiError::bad_request(why.to_string()))?;
        let found = self.link().await?.resolve(&said).await;
        let found = self.settle(found)?;
        let one = only_one(&said, &found).map_err(|why| refused(&LinkError::NotOne(why)))?;
        Ok(one.session)
    }

    /// Have it done.
    pub(super) async fn apply(&mut self, request: &Request) -> Result<wire::Applied, ApiError> {
        let applied = self.link().await?.done(request).await;
        self.settle(applied)
    }

    /// A block of the session that was read last.
    pub(super) fn block(&self, id: &str) -> Result<BlockKey, ApiError> {
        let alias = ids::parse_block(id)?;
        let whole = self.whole()?;
        let block = whole.view.blocks().find(|block| block.alias == alias);
        let missing = || ApiError::not_found(format!("no block {}", ids::block(alias)));
        block.map(|block| block.key).ok_or_else(missing)
    }

    /// A window of the session that was read last.
    pub(super) fn tab(&self, id: &str) -> Result<TabKey, ApiError> {
        let view = self.whole()?.view;
        let named = ids::parse_window(id).filter(|(session, tab)| {
            // The tab may have gone, or never been in this session.
            *session == view.session().key && view.tab(*tab).is_some()
        });
        let missing = || ApiError::not_found(format!("no window {id}"));
        named.map(|(_, tab)| tab).ok_or_else(missing)
    }

    /// The block that has the keyboard in a window, or in the one shown last.
    pub(super) fn focused(&self, window: Option<&str>) -> Result<BlockKey, ApiError> {
        let tab = window.map(|id| self.tab(id)).transpose()?;
        let whole = self.whole()?;
        let tab = tab
            .or_else(|| whole.shown_tab())
            .and_then(|tab| whole.view.tab(tab));
        let block = tab.and_then(|tab| whole.focused(tab));
        block.ok_or_else(|| ApiError::not_found("the session has no windows"))
    }

    /// How the server names a block, to whom the wire is.
    pub(super) fn reference(&self, key: BlockKey) -> Result<wire::BlockRef, ApiError> {
        let link = self.link.as_ref();
        let link = link.ok_or_else(|| internal("no connection"))?;
        link.block(key).map_err(|why| refused(&why))
    }
}

/// The same key in the words of the core.
pub(super) fn core(key: &wire::SessionKey) -> Result<SessionKey, ApiError> {
    same(key).map_err(|why| internal(why.to_string()))
}

/// This host's own sessions.
pub(super) fn sessions(host: &wire::HostView) -> impl Iterator<Item = &wire::Session> {
    let lines = host.sessions.iter().filter(|line| line.host == host.host);
    lines.map(|line| &line.session)
}

/// The session with this id or name.
pub(super) fn find<'a>(
    host: &'a wire::HostView,
    query: &str,
) -> Result<&'a wire::Session, ApiError> {
    let bare = query.strip_prefix("session:").unwrap_or(query);
    let key = sessions(host).find(|session| session.key.to_string() == bare);
    let named = || sessions(host).find(|session| session.name == bare);
    let missing = || ApiError::new("session_not_found", format!("no session {query:?}"));
    key.or_else(named).ok_or_else(missing)
}

/// The greatest number is the last that came.
fn last_shown(host: &wire::HostView, session: SessionKey) -> Option<BlockKey> {
    let clients = host.clients.iter();
    let there = clients.filter(|client| {
        client.session.map(|key| *key.as_bytes()) == Some(*session.as_bytes())
            && client.block.is_some()
    });
    let last = there.max_by_key(|client| client.client.id)?;
    Some(BlockKey::from_bytes(*last.block?.block.as_bytes()))
}

pub(super) fn internal(why: impl Into<String>) -> ApiError {
    ApiError::new("internal", why)
}

/// The server's own word for why it refused.
pub(super) fn reason(why: &LinkError) -> Option<&str> {
    let LinkError::Refused(failed) = why else {
        return None;
    };
    Some(failed.refusal.as_ref()?.reason.as_str())
}

/// What went wrong, in Rex's codes.
pub(super) fn refused(why: &LinkError) -> ApiError {
    let code = match why {
        LinkError::Refused(_) if matches!(reason(why), Some("name_taken" | "changed")) => {
            "conflict"
        }
        LinkError::Refused(failed) => match failed.code {
            ErrorCode::NotFound => "not_found",
            ErrorCode::PermissionDenied => "permission_denied",
            _ => "bad_request",
        },
        LinkError::NotOne(NotOne { candidates, .. }) if candidates.is_empty() => "not_found",
        LinkError::NotOne(_) => "bad_request",
        LinkError::Unreached(why) if matches!(why.kind(), NotFound | ConnectionRefused) => {
            return ApiError::new("no_server", "no phux server is running");
        }
        _ => return internal(format!("phux server: {why}")),
    };
    ApiError::new(code, why.to_string())
}
