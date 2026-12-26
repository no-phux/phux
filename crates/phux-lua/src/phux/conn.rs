//! The one server connection `PhuxHost` keeps, and the reads every method
//! starts from.

use std::path::{Path, PathBuf};

use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::layout_ops::{LayoutOps, LayoutOpsError, ReadArrangement};
use phux_protocol::ids::SessionId;
use phux_protocol::wire::frame::OrgFilter;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

use crate::host::{ApiError, Args};
use crate::rex::args;

use super::view::Arranged;
use super::{errors, ids};

/// First request id of an arrangement read or edit.
const LAYOUT_REQUEST: u32 = 0x5100;
/// First request id of the organization read that labels blocks.
const LABEL_REQUEST: u32 = 0x5200;

/// A lazily opened connection to one server, reopened after it breaks.
#[derive(Debug)]
pub(super) struct Ctx {
    socket: PathBuf,
    conn: Option<Connection>,
}

/// A session and the snapshot it was found in.
#[derive(Debug)]
pub(super) struct Found {
    /// The whole server's state.
    pub(super) snapshot: SessionSnapshot,
    /// The session the call named.
    pub(super) session: SessionInfo,
}

impl Ctx {
    /// A context that connects on first use.
    pub(super) const fn new(socket: PathBuf) -> Self {
        Self { socket, conn: None }
    }

    /// The server's socket.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    /// The open connection, connecting first when there is none.
    pub(super) async fn conn(&mut self) -> Result<&mut Connection, ApiError> {
        if self.conn.is_none() {
            let conn = Connection::connect(&self.socket)
                .await
                .map_err(|error| errors::attach(&error))?;
            self.conn = Some(conn);
        }
        self.conn
            .as_mut()
            .ok_or_else(|| errors::internal("no connection"))
    }

    /// Forgets a connection `error` broke, so the next call reconnects.
    pub(super) fn forget_if_broken(&mut self, error: Option<&AttachError>) {
        if error.is_some_and(errors::breaks_connection) {
            self.conn = None;
        }
    }

    /// Settles a request's result: a broken connection is dropped.
    pub(super) fn settle<T>(&mut self, result: Result<T, AttachError>) -> Result<T, ApiError> {
        result.map_err(|error| {
            self.forget_if_broken(Some(&error));
            errors::attach(&error)
        })
    }

    /// Settles an arrangement request's result.
    pub(super) fn settle_layout<T>(
        &mut self,
        result: Result<T, LayoutOpsError>,
    ) -> Result<T, ApiError> {
        result.map_err(|error| {
            self.forget_if_broken(errors::layout_attach(&error));
            errors::layout(&error)
        })
    }

    /// Settles an organization request's result.
    pub(super) fn settle_org<T>(
        &mut self,
        result: Result<T, phux_client::org::OrgError>,
    ) -> Result<T, ApiError> {
        result.map_err(|error| {
            self.forget_if_broken(errors::org_attach(&error));
            errors::org(&error)
        })
    }

    /// The server's state. A connection that broke since the last call is
    /// redialled once, since a read is safe to repeat.
    pub(super) async fn snapshot(&mut self) -> Result<SessionSnapshot, ApiError> {
        match self.read_snapshot().await {
            Err(_) if self.conn.is_none() => self.read_snapshot().await,
            other => other,
        }
    }

    async fn read_snapshot(&mut self) -> Result<SessionSnapshot, ApiError> {
        let result = phux_client::state::get_state_on(self.conn().await?).await;
        // Only a federation hub reports a partial view, and only for its
        // satellites' panes; the sessions and this server's panes are whole.
        let mut snapshot = self
            .settle(result)
            .map(phux_client::state::StateView::into_snapshot_ignoring_degradation)?;
        self.label_blocks(&mut snapshot).await;
        Ok(snapshot)
    }

    /// Puts each Terminal's label, from its organization record, in its
    /// `title`, where the views read it. A server without records keeps
    /// the snapshot's titles.
    async fn label_blocks(&mut self, snapshot: &mut SessionSnapshot) {
        let Ok(conn) = self.conn().await else {
            return;
        };
        let inventory = phux_client::org::fetch(conn, OrgFilter::All, LABEL_REQUEST).await;
        let Ok(inventory) = self.settle_org(inventory) else {
            return;
        };
        for info in &mut snapshot.resources {
            if let Some(record) = inventory.resource_by_live(&info.id) {
                info.title.clone_from(&record.name);
            }
        }
    }

    /// The session `args.session_id` names.
    /// Without `session_id`, the session that holds `args.block_id`.
    pub(super) async fn session(&mut self, args: &Args) -> Result<Found, ApiError> {
        let query = args::optional(args, "session_id")?;
        let block = args::optional(args, "block_id")?;
        let snapshot = self.snapshot().await?;
        let session = match (query, block) {
            (Some(query), _) => find_session(&snapshot, query)?,
            (None, Some(block)) => {
                let info = find_block(&snapshot, block)?;
                session_of(&snapshot, info).ok_or_else(|| {
                    ApiError::new(
                        "session_not_found",
                        format!("block {block} is in no session"),
                    )
                })?
            }
            (None, None) => return Err(ApiError::bad_request("session_id is required")),
        }
        .clone();
        Ok(Found { snapshot, session })
    }

    /// A session's arrangement; an empty one when the session has none.
    pub(super) async fn arranged(&mut self, session: SessionId) -> Result<Arranged, ApiError> {
        match self.read_arrangement(session).await? {
            Some(read) => Ok(Arranged {
                doc: read.document,
                revision: read.revision.get(),
            }),
            None => Ok(Arranged::default()),
        }
    }

    /// A session's arrangement record, `None` when it has none.
    pub(super) async fn read_arrangement(
        &mut self,
        session: SessionId,
    ) -> Result<Option<ReadArrangement>, ApiError> {
        let conn = self.conn().await?;
        let result = LayoutOps::new(conn, session, LAYOUT_REQUEST)
            .read_arrangement()
            .await;
        match result {
            Err(LayoutOpsError::MissingLayout) => Ok(None),
            other => self.settle_layout(other).map(Some),
        }
    }

    /// A session's arrangement revision, 0 when it has none.
    pub(super) async fn revision(&mut self, session: SessionId) -> Result<u64, ApiError> {
        Ok(self.arranged(session).await?.revision)
    }

    /// An arrangement edit on `session`.
    pub(super) async fn layout_ops(
        &mut self,
        session: SessionId,
    ) -> Result<LayoutOps<'_>, ApiError> {
        Ok(LayoutOps::new(self.conn().await?, session, LAYOUT_REQUEST))
    }
}

/// The session `query` names in `snapshot`.
pub(super) fn find_session<'a>(
    snapshot: &'a SessionSnapshot,
    query: &str,
) -> Result<&'a SessionInfo, ApiError> {
    snapshot
        .sessions
        .iter()
        .find(|session| ids::names_session(session, query))
        .ok_or_else(|| ApiError::new("session_not_found", format!("no session {query}")))
}

/// The Terminal `id` names in `snapshot`.
pub(super) fn find_block<'a>(
    snapshot: &'a SessionSnapshot,
    id: &str,
) -> Result<&'a ResourceInfo, ApiError> {
    let id = ids::parse_block(id)?;
    snapshot
        .resources
        .iter()
        .find(|info| info.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no block {}", ids::block_id(&id))))
}

/// The session that holds `block`.
pub(super) fn session_of<'a>(
    snapshot: &'a SessionSnapshot,
    block: &ResourceInfo,
) -> Option<&'a SessionInfo> {
    let id = phux_client::resource::session_of(snapshot, &block.id)?;
    snapshot.sessions.iter().find(|session| session.id == id)
}
