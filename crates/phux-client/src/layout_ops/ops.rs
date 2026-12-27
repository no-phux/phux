use phux_protocol::ids::SessionId;
use phux_protocol::wire::frame::{OrgFilter, Refusal};

use crate::attach::connection::Connection;
use crate::layout::ArrangementDoc;
use crate::layout::wire::HandleMap;
use crate::org::{self, OrgError};

use super::{LayoutOpsError, ReadArrangement};

/// Layout client over a dedicated [`Connection`], allocating request ids from
/// `first_request_id`.
#[derive(Debug)]
pub(crate) struct LayoutOps<'a> {
    conn: &'a mut Connection,
    session: SessionId,
    next_request_id: u32,
}

impl<'a> LayoutOps<'a> {
    /// Edit `session`'s arrangement, allocating request ids at `first_request_id`.
    #[must_use]
    pub(crate) const fn new(
        conn: &'a mut Connection,
        session: SessionId,
        first_request_id: u32,
    ) -> Self {
        Self {
            conn,
            session,
            next_request_id: first_request_id,
        }
    }

    /// Read this session's arrangement in handle space.
    ///
    /// # Errors
    ///
    /// As [`Self::read_arrangement`].
    pub(crate) async fn read(&mut self) -> Result<ArrangementDoc, LayoutOpsError> {
        self.read_arrangement().await.map(|read| read.document)
    }

    /// Read this session's arrangement record with its key, revision, and
    /// key translation.
    ///
    /// # Errors
    ///
    /// [`LayoutOpsError::MissingLayout`] when the session has no arrangement
    /// (or is not listed), [`LayoutOpsError::Org`] for a failed request.
    pub(crate) async fn read_arrangement(&mut self) -> Result<ReadArrangement, LayoutOpsError> {
        let request_id = self.allocate_request_id();
        let inventory = org::fetch(self.conn, OrgFilter::All, request_id).await?;
        self.next_request_id = self.next_request_id.wrapping_add(64);
        let session = inventory
            .session_by_live(self.session)
            .ok_or(LayoutOpsError::MissingLayout)?;
        let key = session.arrangement.ok_or(LayoutOpsError::MissingLayout)?;
        let session_key = session.key;
        let handles = HandleMap::from_pairs(
            inventory
                .members(&session_key)
                .map(|record| (record.key, record.live.clone())),
        );
        let request_id = self.allocate_request_id();
        let value = match org::arrangement(self.conn, request_id, key).await {
            Ok(value) => value,
            Err(OrgError::Refused(Refusal::NotFound)) => return Err(LayoutOpsError::MissingLayout),
            Err(err) => return Err(err.into()),
        };
        let (document, binding) = crate::layout::wire::from_protocol(&value.document, &handles);
        Ok(ReadArrangement {
            document,
            key,
            revision: value.revision,
            handles,
            binding,
            authority: inventory.authority,
            stored: value,
            members: inventory
                .resources
                .into_iter()
                .filter(|record| record.session == session_key)
                .collect(),
        })
    }

    const fn allocate_request_id(&mut self) -> u32 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        id
    }
}
