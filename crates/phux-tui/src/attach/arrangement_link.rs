//! The attached session's arrangement record, read and written over a
//! dedicated control connection.
//!
//! The attach connection streams pane output, so the correlated helpers in
//! [`phux_client::layout_ops`] run on a second connection: `ARRANGEMENT_GET`,
//! and `ARRANGEMENT_REPLACE` as a compare-and-swap retried on conflict.
//! `ARRANGEMENT_CHANGED` still arrives on the attach connection. A link that
//! cannot connect reports the failure and retries on the next operation.

use phux_client::layout_ops::{LayoutOps, LayoutOpsError, ReadArrangement};
use phux_protocol::ResourceId;
use phux_protocol::ids::{ResourceKey, SessionId};
use phux_protocol::wire::frame::{
    ArrangementGroup, ArrangementOwner, ArrangementValue, EntryTarget, ResourceRecord,
};

use crate::attach::{Dial, connection::Connection};
use crate::layout::ArrangementDoc;

/// Request ids one operation may use before the next starts: a read fetches
/// every organization page and the arrangement.
const REQUEST_ID_STRIDE: u32 = 1024;

/// A dedicated connection editing one session's arrangement record.
pub(in crate::attach) struct ArrangementLink {
    dial: Dial,
    session: SessionId,
    conn: Option<Connection>,
    next_request_id: u32,
    /// Whether a read has succeeded: until one has, the client holds no
    /// copy of the stored arrangement to write over, so it must not write.
    loaded: bool,
    /// The arrangement this client's copy last matched: what was read, or
    /// what it saved since. A save sends the difference from it, so what
    /// other clients did meanwhile stays. Until a read is adopted, the
    /// stand-in shown instead, so what was opened over that is known.
    base: ArrangementDoc,
    /// Last read's key-space data, from the same cut as the presented layout.
    action_placement: Option<ActionPlacement>,
    /// Last successful identity survives failed reads, without granting authority.
    identity: Option<(
        phux_protocol::ids::AuthorityId,
        phux_protocol::ids::ArrangementKey,
        Option<Vec<u8>>,
    )>,
    geometry_reset_owed: bool,
    /// Loop tests: a record held here instead of on a server.
    #[cfg(test)]
    memory: Option<Memory>,
}

/// The record a test link reads and writes, and how often it was written.
#[cfg(test)]
#[derive(Debug, Default)]
pub(in crate::attach) struct Memory {
    pub(in crate::attach) stored: Option<ArrangementDoc>,
    pub(in crate::attach) writes: usize,
}

/// Durable evidence from the last arrangement read.
#[derive(Debug)]
pub(in crate::attach) struct ActionPlacement {
    server: Option<Vec<u8>>,
    authority: phux_protocol::ids::AuthorityId,
    stored: ArrangementValue,
    members: Vec<ResourceRecord>,
}

impl ActionPlacement {
    /// User titles for live members of the arrangement's session.
    pub(in crate::attach) fn pane_titles(
        &self,
    ) -> impl Iterator<Item = (&phux_protocol::ResourceId, &Option<String>)> {
        self.members
            .iter()
            .filter_map(|pane| Some((pane.live.as_ref()?, &pane.name)))
    }

    /// Cached presentation identity, never a grant of execution authority.
    pub(in crate::attach) fn matches_arrangement(
        &self,
        target: &phux_plugin::ActionTarget,
    ) -> bool {
        target.authority.as_deref() == Some(self.authority.to_string().as_str())
            && target.arrangement.as_deref() == Some(self.stored.key.to_string().as_str())
    }

    pub(in crate::attach) fn capture(
        &self,
        target: &mut phux_plugin::ActionTarget,
        group: Option<[u8; 16]>,
        focused: Option<&ResourceId>,
    ) {
        target.authority = Some(self.authority.to_string());
        target.arrangement = Some(self.stored.key.to_string());
        match self.stored.owner {
            ArrangementOwner::Session(session) => target.session = Some(session.to_string()),
            ArrangementOwner::Workspace(workspace) => {
                target.workspace = Some(workspace.to_string());
            }
            _ => {}
        }
        let group = self
            .stored
            .document
            .groups
            .iter()
            .find(|row| Some(row.id) == group);
        target.group = group.map(|group| hex_id(&group.id));
        let Some(focused) = focused else { return };
        let record = self
            .members
            .iter()
            .find(|member| member.live.as_ref() == Some(focused));
        target.resource = record.map(|record| record.key.to_string());
        let activation = record.and_then(|record| record.activation);
        target.activation = activation.map(|activation| activation.id.get());
        target.instance = activation.map(|activation| hex_id(activation.instance.as_bytes()));
        target.entry = group.and_then(|group| exact_entry(group, record, focused));
        if target.entry.is_none() {
            // Floating or not-yet-placed focus has no observed entry in this
            // group, even though the layout underneath has an active group.
            target.group = None;
        }
    }
}

fn exact_entry(
    group: &ArrangementGroup,
    record: Option<&ResourceRecord>,
    focused: &ResourceId,
) -> Option<String> {
    let target = match focused {
        ResourceId::Local { .. } => EntryTarget::Member(record?.key),
        ResourceId::Satellite { host, id } => EntryTarget::Satellite {
            host: host.clone(),
            id: *id,
        },
    };
    phux_client_core::layout::wire::unique_entry_for_target(group, &target)
        .map(|entry| hex_id(&entry))
}

fn hex_id(id: &[u8; 16]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(32);
    for byte in id {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

impl std::fmt::Debug for ArrangementLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArrangementLink")
            .field("session", &self.session)
            .field("connected", &self.conn.is_some())
            .field("loaded", &self.loaded)
            .finish_non_exhaustive()
    }
}

impl ArrangementLink {
    /// A link for `session` on `dial`. It connects on first use and
    /// reconnects after a transport failure.
    pub(in crate::attach) const fn lazy(dial: Dial, session: SessionId) -> Self {
        Self {
            dial,
            session,
            conn: None,
            next_request_id: 1,
            loaded: false,
            base: ArrangementDoc::from_groups(Vec::new()),
            action_placement: None,
            identity: None,
            geometry_reset_owed: false,
            #[cfg(test)]
            memory: None,
        }
    }

    /// A link over an in-memory record holding `stored`.
    #[cfg(test)]
    pub(in crate::attach) fn memory(session: SessionId, stored: Option<ArrangementDoc>) -> Self {
        let mut link = Self::lazy(Dial::uds(std::path::Path::new("/nonexistent")), session);
        link.memory = Some(Memory { stored, writes: 0 });
        link
    }

    /// The in-memory record of a [`Self::memory`] link.
    #[cfg(test)]
    pub(in crate::attach) const fn stored(&self) -> &Memory {
        self.memory.as_ref().expect("a memory link")
    }

    /// Whether a read has succeeded on this link. A read that failed is
    /// "not loaded", never "absent": the stored arrangement may hold groups
    /// this client has not seen, so nothing may be written until it has.
    pub(in crate::attach) const fn loaded(&self) -> bool {
        self.loaded
    }

    /// This client shows `shown` in place of a layout it has not adopted.
    /// That is no edit of the stored one, so nothing may be saved until a
    /// read is adopted.
    pub(in crate::attach) fn stand_in(&mut self, shown: &ArrangementDoc) {
        self.loaded = false;
        self.base = shown.clone();
    }

    /// The panes `document` places that the arrangement it was made from
    /// did not have.
    pub(in crate::attach) fn placed_since(&self, document: &ArrangementDoc) -> Vec<ResourceId> {
        let mut placed = document.panes();
        placed.retain(|pane| self.base.group_of(pane).is_none());
        placed
    }

    /// Consume a proven arrangement identity change, not an I/O failure.
    pub(in crate::attach) fn take_geometry_reset(&mut self) -> bool {
        std::mem::take(&mut self.geometry_reset_owed)
    }

    /// The session this link edits.
    pub(in crate::attach) const fn session(&self) -> SessionId {
        self.session
    }

    pub(in crate::attach) fn action_placement(
        &self,
        conn: &Connection,
    ) -> Option<&ActionPlacement> {
        // The arrangement door may have redialed a replacement server while
        // the original attach is still draining. Never join their handles.
        let server = conn.server_id()?;
        self.action_placement
            .as_ref()
            .filter(|placement| placement.server.as_deref() == Some(server))
    }

    /// Whether `resource` is a member that had no live handle at the last
    /// read, so the document that read gave leaves it out.
    pub(in crate::attach) fn lacks_live(&self, resource: &ResourceKey) -> bool {
        self.action_placement.as_ref().is_some_and(|placement| {
            placement
                .members
                .iter()
                .any(|member| member.key == *resource && member.live.is_none())
        })
    }

    /// Read the session's arrangement in handle space; `Ok(None)` when the
    /// server lists the session without one.
    ///
    /// # Errors
    ///
    /// Transport, refusal, or translation failures.
    pub(in crate::attach) async fn read(
        &mut self,
    ) -> Result<Option<ArrangementDoc>, LayoutOpsError> {
        #[cfg(test)]
        if let Some(memory) = &self.memory {
            self.loaded = true;
            self.base = memory.stored.clone().unwrap_or_default();
            return Ok(memory.stored.clone());
        }
        let session = self.session;
        let first = self.take_request_ids();
        self.action_placement = None;
        let conn = self.connection().await?;
        let server = conn.server_id().map(<[u8]>::to_vec);
        let result = LayoutOps::new(conn, session, first)
            .read_arrangement()
            .await;
        let read = match result {
            Ok(ReadArrangement {
                document,
                stored,
                authority,
                members,
                ..
            }) => {
                self.observe_identity(authority, stored.key, server.as_deref());
                self.action_placement = Some(ActionPlacement {
                    server,
                    authority,
                    stored,
                    members,
                });
                Some(document)
            }
            Err(LayoutOpsError::MissingLayout) => {
                self.geometry_reset_owed |= self.identity.take().is_some();
                None
            }
            Err(err) => return Err(self.settle(err)),
        };
        self.loaded = true;
        self.base = read.clone().unwrap_or_default();
        Ok(read)
    }

    /// Save what `document` changes against the last read or save, on top of
    /// what other clients stored since.
    ///
    /// # Errors
    ///
    /// Transport, refusal, or translation failures, and
    /// [`LayoutOpsError::Overlap`] when another client changed the same tab.
    pub(in crate::attach) async fn write(
        &mut self,
        document: &ArrangementDoc,
    ) -> Result<(), LayoutOpsError> {
        #[cfg(test)]
        if let Some(memory) = self.memory.as_mut() {
            let stored = memory.stored.take().unwrap_or_default();
            let merged = crate::layout::rebase(&self.base, document, &stored, |_| false);
            memory.stored = Some(merged.clone().unwrap_or(stored));
            merged?;
            memory.writes += 1;
            self.base = document.clone();
            return Ok(());
        }
        let session = self.session;
        let first = self.take_request_ids();
        let base = std::mem::take(&mut self.base);
        let result = match self.connection().await {
            Ok(conn) => {
                LayoutOps::new(conn, session, first)
                    .save(&base, document)
                    .await
            }
            Err(err) => Err(err),
        };
        match result {
            // Not what was stored, which may hold another client's edits
            // `document` lacks: those would look like removals next time.
            Ok(_) => {
                self.base = document.clone();
                Ok(())
            }
            Err(err) => {
                self.base = base;
                Err(self.settle(err))
            }
        }
    }

    fn observe_identity(
        &mut self,
        authority: phux_protocol::ids::AuthorityId,
        key: phux_protocol::ids::ArrangementKey,
        server: Option<&[u8]>,
    ) {
        // An absent/unproven nonce cannot establish replacement. Keep the
        // last proven incarnation until a successful read proves another.
        let incarnation = server.map(<[u8]>::to_vec).or_else(|| {
            self.identity
                .as_ref()
                .and_then(|identity| identity.2.clone())
        });
        let identity = Some((authority, key, incarnation));
        self.geometry_reset_owed |= self.identity != identity;
        self.identity = identity;
    }

    async fn connection(&mut self) -> Result<&mut Connection, LayoutOpsError> {
        if self.conn.is_none() {
            self.conn = Some(Connection::connect_dial(&self.dial).await?);
        }
        self.conn
            .as_mut()
            .ok_or_else(|| LayoutOpsError::Refused("no control connection".to_owned()))
    }

    /// Drop a connection a transport failure broke; the next operation
    /// reconnects.
    fn settle(&mut self, err: LayoutOpsError) -> LayoutOpsError {
        if matches!(
            err,
            LayoutOpsError::Transport(_)
                | LayoutOpsError::Org(
                    phux_client::org::OrgError::Attach(_)
                        | phux_client::org::OrgError::OutcomeUnknown { .. }
                )
        ) {
            self.conn = None;
        }
        err
    }

    const fn take_request_ids(&mut self) -> u32 {
        let first = self.next_request_id;
        self.next_request_id = first.wrapping_add(REQUEST_ID_STRIDE);
        first
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::significant_drop_tightening, reason = "tests")]

    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{
        ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
        SessionLifetime,
    };

    use super::*;
    use crate::layout::{SplitDir, leaves, split_at};

    #[test]
    fn entry_identity_is_missing_for_duplicate_presentations_in_one_group() {
        let resource = ResourceId::satellite("worker", 7);
        let target = EntryTarget::Satellite {
            host: "worker".into(),
            id: 7,
        };
        let mut entry = EntryRef::new([1; 16], target.clone());
        let group = |entry| ArrangementGroup::new([3; 16], None, ArrangementNode::Leaf(entry));
        assert_eq!(
            exact_entry(&group(entry.clone()), None, &resource),
            Some("01".repeat(16))
        );
        entry.tabs.push(EntryRef::new([2; 16], target));
        assert_eq!(exact_entry(&group(entry), None, &resource), None);
    }

    /// The link reads the record in handle space and writes an edit back
    /// whole; the read after the write sees it.
    #[tokio::test]
    async fn reads_and_writes_the_session_arrangement() {
        let mut fixture = OrgFixture::new();
        let work = fixture.session("work", SessionLifetime::Persistent);
        let a = fixture.shell(work);
        let b = fixture.shell(work);
        fixture.arrangement(
            work,
            WireDoc {
                groups: vec![ArrangementGroup {
                    locked: false,
                    id: [7; 16],
                    name: Some("main".to_owned()),
                    tree: ArrangementNode::Leaf(EntryRef::new([1; 16], EntryTarget::Member(a))),
                }],
            },
        );
        let session = fixture.live_session(&work).unwrap();
        let (pane_a, pane_b) = (fixture.live(&a).unwrap(), fixture.live(&b).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let spec = ScriptSpec::new().organization(fixture);
        let (socket, _server) = serve_one(dir.path(), spec);
        let mut link = ArrangementLink::lazy(Dial::uds(&socket), session);
        let mut document = link.read().await.unwrap().expect("an arrangement");
        assert_eq!(document.groups[0].name, "main");
        let tree = document.groups[0].state.tree.clone().unwrap();
        assert_eq!(leaves(&tree), vec![pane_a.clone()]);

        document.groups[0].state.tree =
            Some(split_at(&tree, &pane_a, &pane_b, SplitDir::Vertical, 0.5).unwrap());
        // A satellite leaf is presentation only, and survives the round trip
        // (R21).
        let edge =
            phux_protocol::ResourceId::satellite(phux_protocol::ids::SatelliteHost::new("edge"), 9);
        document.add_group("edge".to_owned(), edge.clone());
        link.write(&document).await.unwrap();
        let read = link.read().await.unwrap().expect("an arrangement");
        assert_eq!(
            leaves(read.groups[0].state.tree.as_ref().unwrap()),
            vec![pane_a, pane_b]
        );
        assert_eq!(
            leaves(read.groups[1].state.tree.as_ref().unwrap()),
            vec![edge]
        );
    }

    /// A revision race that exhausts the compare-and-swap is refused, logged
    /// where the default info filter shows it, and leaves the stored groups
    /// untouched.
    #[tokio::test(flavor = "current_thread")]
    async fn an_exhausted_revision_conflict_is_logged_and_not_committed() {
        let mut fixture = OrgFixture::new();
        let work = fixture.session("work", SessionLifetime::Persistent);
        let pane = fixture.shell(work);
        let extra = fixture.shell(work);
        fixture.arrangement(
            work,
            WireDoc {
                groups: vec![ArrangementGroup {
                    locked: false,
                    id: [7; 16],
                    name: Some("main".to_owned()),
                    tree: ArrangementNode::Leaf(EntryRef::new([1; 16], EntryTarget::Member(pane))),
                }],
            },
        );
        let fixture = fixture.inject_conflicts(phux_client::org::MAX_CAS_ATTEMPTS);
        let session = fixture.live_session(&work).unwrap();
        let extra_live = fixture.live(&extra).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let spec = ScriptSpec::new().organization(fixture);
        let (socket, _server) = serve_one(dir.path(), spec);
        let mut link = ArrangementLink::lazy(Dial::uds(&socket), session);
        let mut document = link.read().await.unwrap().expect("an arrangement");
        document.add_group("extra".to_owned(), extra_live);

        let buf = crate::test_util::LogBuf::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(buf.clone())
            .finish();
        let _subscriber = tracing::subscriber::set_default(subscriber);
        tracing::callsite::rebuild_interest_cache();
        let err = link.write(&document).await.unwrap_err();
        assert!(
            matches!(err, LayoutOpsError::Conflict),
            "exhausted compare-and-swap: {err:?}"
        );

        let again = link.read().await.unwrap().expect("an arrangement");
        assert_eq!(again.groups.len(), 1);
        assert_eq!(again.groups[0].name, "main");
        let log = buf.text();
        assert!(
            log.contains("arrangement save refused") && log.contains("conflict"),
            "{log}"
        );
    }
}
