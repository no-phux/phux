use phux_protocol::ids::{ResourceId, SessionId};
use phux_protocol::wire::frame::{Command, OrgFilter, Refusal};
use tracing::{debug, info};

use crate::attach::connection::Connection;
use crate::layout::ArrangementDoc;
use crate::layout::wire::HandleMap;
use crate::org::{self, OrgError, OrgOutcome};

use super::apply_mutation;
use super::{LayoutMutation, LayoutOpsError, ReadArrangement};
use crate::layout::{adopt_unarranged_groups, rebase};

/// Layout client over a dedicated [`Connection`], allocating request ids from
/// `first_request_id`.
#[derive(Debug)]
pub struct LayoutOps<'a> {
    conn: &'a mut Connection,
    session: SessionId,
    next_request_id: u32,
}

impl<'a> LayoutOps<'a> {
    /// Edit `session`'s arrangement, allocating request ids at `first_request_id`.
    #[must_use]
    pub const fn new(conn: &'a mut Connection, session: SessionId, first_request_id: u32) -> Self {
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
    pub async fn read(&mut self) -> Result<ArrangementDoc, LayoutOpsError> {
        self.read_arrangement().await.map(|read| read.document)
    }

    /// Read this session's arrangement record with its key, revision, and
    /// key translation.
    ///
    /// # Errors
    ///
    /// [`LayoutOpsError::MissingLayout`] when the session has no arrangement
    /// (or is not listed), [`LayoutOpsError::Org`] for a failed request.
    pub async fn read_arrangement(&mut self) -> Result<ReadArrangement, LayoutOpsError> {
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

    /// Replace the arrangement `read` came from with `document`, naming the
    /// revision it was read at. `Ok(None)` when another writer committed
    /// first (`CONFLICT`): read again and redo the edit.
    async fn replace(
        &mut self,
        read: &ReadArrangement,
        document: &ArrangementDoc,
    ) -> Result<Option<ArrangementDoc>, LayoutOpsError> {
        let wire = crate::layout::wire::to_protocol(document, &read.handles, &read.binding)?;
        let command = Command::replace_arrangement(
            org::mint_operation(),
            read.key,
            read.revision,
            wire,
            self.conn.server_features_ext(),
        );
        debug!(
            arrangement = %read.key,
            expected = read.revision.get(),
            groups = document.groups.len(),
            path = "arrangement",
            "arrangement save attempt"
        );
        let request_id = self.allocate_request_id();
        match org::request(self.conn, request_id, command).await?.0 {
            OrgOutcome::Committed(_) => {
                debug!(
                    arrangement = %read.key,
                    revision = read.revision.get().saturating_add(1),
                    groups = document.groups.len(),
                    path = "arrangement",
                    "arrangement save committed"
                );
                Ok(Some(document.clone()))
            }
            OrgOutcome::Refused(Refusal::Conflict { current }) => {
                debug!(
                    arrangement = %read.key,
                    expected = read.revision.get(),
                    current = current.get(),
                    "arrangement save conflict; retrying"
                );
                Ok(None)
            }
            OrgOutcome::Refused(refusal) => {
                info!(
                    arrangement = %read.key,
                    expected = read.revision.get(),
                    groups = document.groups.len(),
                    reason = refusal.as_str(),
                    path = "arrangement",
                    "arrangement save refused"
                );
                Err(LayoutOpsError::Refused(crate::org::refusal_sentence(
                    &refusal,
                )))
            }
            OrgOutcome::Error { message, .. } => Err(LayoutOpsError::Refused(message)),
            other => Err(LayoutOpsError::Refused(format!(
                "unexpected reply: {other:?}"
            ))),
        }
    }

    /// Edit the arrangement with `edit`, compare-and-swap, retrying on
    /// conflict against a fresh read.
    async fn edit_arrangement(
        &mut self,
        mut edit: impl FnMut(&mut ArrangementDoc) -> Result<(), LayoutOpsError>,
    ) -> Result<ArrangementDoc, LayoutOpsError> {
        for _ in 0..org::MAX_CAS_ATTEMPTS {
            let read = self.read_arrangement().await?;
            let mut document = read.document.clone();
            edit(&mut document)?;
            if let Some(written) = self.replace(&read, &document).await? {
                return Ok(written);
            }
        }
        log_conflict_exhausted();
        Err(LayoutOpsError::Conflict)
    }

    /// Read, mutate, and compare-and-swap.
    ///
    /// # Errors
    ///
    /// Returns transport errors, a mutation-specific rejection, or
    /// [`LayoutOpsError::Conflict`].
    pub(crate) async fn mutate(
        &mut self,
        mutation: LayoutMutation,
    ) -> Result<ArrangementDoc, LayoutOpsError> {
        self.edit_arrangement(|document| apply_mutation(document, &mutation))
            .await
    }

    /// Mutate the arrangement after seeding it from `fallback`: each
    /// `fallback` group none of whose
    /// panes is arranged yet is appended before the mutation applies: an
    /// empty arrangement takes `fallback` whole, and a member that is not
    /// arranged (a seed never placed, or a closed view) gets a new group
    /// rather than failing the edit.
    ///
    /// # Errors
    ///
    /// As [`Self::mutate`].
    pub(crate) async fn mutate_or_seed(
        &mut self,
        fallback: ArrangementDoc,
        mutation: LayoutMutation,
    ) -> Result<ArrangementDoc, LayoutOpsError> {
        self.edit_arrangement(|document| {
            adopt_unarranged_groups(document, &fallback);
            apply_mutation(document, &mutation)
        })
        .await
    }

    /// Save `edited`, a copy of the arrangement this client read as `base`
    /// and then changed. The change is redone on a fresh read
    /// ([`rebase`]), so what another client did since `base` stays; nothing
    /// is sent when the server already holds the result. Returns the
    /// arrangement as stored.
    ///
    /// # Errors
    ///
    /// As [`Self::mutate`], and [`LayoutOpsError::Overlap`] when another
    /// client changed the same tab: nothing was written.
    pub async fn save(
        &mut self,
        base: &ArrangementDoc,
        edited: &ArrangementDoc,
    ) -> Result<ArrangementDoc, LayoutOpsError> {
        for _ in 0..org::MAX_CAS_ATTEMPTS {
            let read = self.read_arrangement().await?;
            let gone = |pane: &ResourceId| pane.is_local() && read.handles.key(pane).is_none();
            let merged = rebase(base, edited, &read.document, gone).inspect_err(|conflict| {
                info!(
                    arrangement = %read.key,
                    reason = %conflict,
                    path = "arrangement",
                    "arrangement save refused"
                );
            })?;
            // Compared as each would be written: focus is no change.
            let written = |document: &ArrangementDoc| {
                crate::layout::wire::to_protocol(document, &read.handles, &read.binding)
            };
            if written(&merged)? == written(&read.document)? {
                return Ok(merged);
            }
            if let Some(written) = self.replace(&read, &merged).await? {
                return Ok(written);
            }
        }
        log_conflict_exhausted();
        Err(LayoutOpsError::Conflict)
    }

    const fn allocate_request_id(&mut self) -> u32 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        id
    }
}

/// A compare-and-swap gave up. Retries that still have attempts left stay at
/// debug; exhausting them is the refusal an operator can see at info.
fn log_conflict_exhausted() {
    info!(
        attempts = org::MAX_CAS_ATTEMPTS,
        reason = "conflict",
        path = "arrangement",
        "arrangement save refused"
    );
}
