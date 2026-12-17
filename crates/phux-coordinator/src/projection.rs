//! Typed projection records and the pure reducer over ordered events.
//!
//! Object state lives only in the event log. Every event carries one complete
//! record; the reducer replaces that object with the record and requires
//! revisions to advance contiguously from one. [`Projection::replay`] is pure
//! over a slice of events, and the live projection [`crate::Coordinator::project`]
//! returns is fed by the same [`Projection::apply`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::command::{
    BindingEndReason, BindingRef, ObjectKind, ObjectRef, RetentionPolicy, SignalKind,
};
use crate::error::Error;
use crate::event::Event;
use crate::id::{BindingId, EventCut, ObjectRevision, ObjectiveId, RunId, SignalId, WorkSessionId};

/// Lifecycle of an objective record (spec §7 snapshot `state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveState {
    /// Accepting runs.
    Active,
    /// Finished.
    Completed,
    /// Abandoned.
    Cancelled,
}

/// Lifecycle of a run record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Created but not started.
    Planned,
    /// Executing.
    Running,
    /// Paused.
    Paused,
    /// Finished successfully.
    Completed,
    /// Cancelled.
    Cancelled,
    /// Ended in failure.
    Failed,
}

/// Lifecycle of a work session record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkSessionState {
    /// Eligible to hold a binding.
    Active,
    /// Ended; no new binding may be opened.
    Ended,
}

/// Lifecycle of a binding record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingState {
    /// The binding is the session's active binding.
    Active,
    /// The binding is over and only its history remains.
    Ended,
}

/// Lifecycle of a signal record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalState {
    /// Raised and not yet handled.
    Open,
    /// A person or agent acknowledged it.
    Acknowledged,
    /// Suppressed by policy.
    Suppressed,
    /// Resolved.
    Resolved,
}

/// One objective record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectiveRecord {
    /// Objective identity.
    pub id: ObjectiveId,
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Schema of `document`.
    pub document_schema: u16,
    /// Canonical document text.
    pub document: String,
    /// Projected lifecycle.
    pub state: ObjectiveState,
    /// Creation time, seconds since the Unix epoch.
    pub created_at: u64,
    /// Last change time, seconds since the Unix epoch.
    pub updated_at: u64,
}

/// One run record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Run identity.
    pub id: RunId,
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Objective the run belongs to.
    pub objective_id: ObjectiveId,
    /// Attempt ordinal within the objective.
    pub attempt: u32,
    /// Projected lifecycle.
    pub state: RunState,
    /// Creation time, seconds since the Unix epoch.
    pub created_at: u64,
    /// Last change time, seconds since the Unix epoch.
    pub updated_at: u64,
}

/// One work session record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkSessionRecord {
    /// Session identity.
    pub id: WorkSessionId,
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Run the session belongs to.
    pub run_id: RunId,
    /// Projected lifecycle.
    pub state: WorkSessionState,
    /// The one active binding, when there is one.
    pub active_binding: Option<BindingId>,
    /// Creation time, seconds since the Unix epoch.
    pub created_at: u64,
    /// Last change time, seconds since the Unix epoch.
    pub updated_at: u64,
}

/// One immutable binding record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRecord {
    /// Binding identity.
    pub id: BindingId,
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Session the binding belongs to.
    pub work_session_id: WorkSessionId,
    /// Exact typed reference; never a heuristic match.
    pub reference: BindingRef,
    /// Projected lifecycle.
    pub state: BindingState,
    /// Why the binding ended, once ended.
    pub end_reason: Option<BindingEndReason>,
    /// Open time, seconds since the Unix epoch.
    pub opened_at: u64,
    /// End time, seconds since the Unix epoch.
    pub ended_at: Option<u64>,
}

/// One signal record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalRecord {
    /// Signal identity.
    pub id: SignalId,
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Session the signal was raised on.
    pub work_session_id: WorkSessionId,
    /// Closed signal kind.
    pub kind: SignalKind,
    /// Projected lifecycle.
    pub state: SignalState,
    /// Human message.
    pub message: String,
    /// Creation time, seconds since the Unix epoch.
    pub created_at: u64,
    /// Last change time, seconds since the Unix epoch.
    pub updated_at: u64,
}

/// The singleton retention policy record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionRecord {
    /// Revision this record is at.
    pub revision: ObjectRevision,
    /// Current policy.
    pub policy: RetentionPolicy,
    /// Last change time, seconds since the Unix epoch.
    pub updated_at: u64,
}

/// The complete record one event carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum EventPayload {
    /// An objective record.
    Objective(ObjectiveRecord),
    /// A run record.
    Run(RunRecord),
    /// A work session record.
    WorkSession(WorkSessionRecord),
    /// A binding record.
    Binding(BindingRecord),
    /// A signal record.
    Signal(SignalRecord),
    /// The retention policy record.
    Retention(RetentionRecord),
}

impl EventPayload {
    /// The object this record is about.
    #[must_use]
    pub fn object_ref(&self) -> ObjectRef {
        match self {
            Self::Objective(record) => ObjectRef::from(record.id),
            Self::Run(record) => ObjectRef::from(record.id),
            Self::WorkSession(record) => ObjectRef::from(record.id),
            Self::Binding(record) => ObjectRef::from(record.id),
            Self::Signal(record) => ObjectRef::from(record.id),
            Self::Retention(_) => ObjectRef::retention(),
        }
    }

    /// The revision the object is at after this event.
    #[must_use]
    pub const fn revision(&self) -> ObjectRevision {
        match self {
            Self::Objective(record) => record.revision,
            Self::Run(record) => record.revision,
            Self::WorkSession(record) => record.revision,
            Self::Binding(record) => record.revision,
            Self::Signal(record) => record.revision,
            Self::Retention(record) => record.revision,
        }
    }
}

/// The projected state of the whole coordinator authority.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Projection {
    objectives: BTreeMap<ObjectiveId, ObjectiveRecord>,
    runs: BTreeMap<RunId, RunRecord>,
    work_sessions: BTreeMap<WorkSessionId, WorkSessionRecord>,
    bindings: BTreeMap<BindingId, BindingRecord>,
    signals: BTreeMap<SignalId, SignalRecord>,
    retention: Option<RetentionRecord>,
    event_cut: EventCut,
}

impl Projection {
    /// An empty projection at [`EventCut::ZERO`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reduce `events`, which must start at the beginning of the log.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] when sequences do not increase strictly or a record
    /// revision is not the contiguous successor of the previous one.
    pub fn replay(events: &[Event]) -> Result<Self, Error> {
        let mut projection = Self::new();
        for event in events {
            projection.apply(event)?;
        }
        Ok(projection)
    }

    /// Apply one next event.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] when the event does not follow the projected cut or
    /// its record revision is not the expected successor.
    pub fn apply(&mut self, event: &Event) -> Result<(), Error> {
        if event.sequence.get() <= self.event_cut.get() {
            return Err(Error::Corrupt(
                "event sequence is not strictly increasing".to_owned(),
            ));
        }
        match &event.payload {
            EventPayload::Objective(record) => {
                let expected = next_revision(self.objectives.get(&record.id).map(|r| r.revision))?;
                check_revision("objective", &record.id.to_hex(), expected, record.revision)?;
                self.objectives.insert(record.id, record.clone());
            }
            EventPayload::Run(record) => {
                let expected = next_revision(self.runs.get(&record.id).map(|r| r.revision))?;
                check_revision("run", &record.id.to_hex(), expected, record.revision)?;
                self.runs.insert(record.id, record.clone());
            }
            EventPayload::WorkSession(record) => {
                let expected =
                    next_revision(self.work_sessions.get(&record.id).map(|r| r.revision))?;
                check_revision(
                    "work session",
                    &record.id.to_hex(),
                    expected,
                    record.revision,
                )?;
                self.work_sessions.insert(record.id, record.clone());
            }
            EventPayload::Binding(record) => {
                let expected = next_revision(self.bindings.get(&record.id).map(|r| r.revision))?;
                check_revision("binding", &record.id.to_hex(), expected, record.revision)?;
                self.bindings.insert(record.id, record.clone());
            }
            EventPayload::Signal(record) => {
                let expected = next_revision(self.signals.get(&record.id).map(|r| r.revision))?;
                check_revision("signal", &record.id.to_hex(), expected, record.revision)?;
                self.signals.insert(record.id, record.clone());
            }
            EventPayload::Retention(record) => {
                let expected = next_revision(self.retention.as_ref().map(|r| r.revision))?;
                check_revision(
                    "admin record",
                    &ObjectRef::retention().id_hex(),
                    expected,
                    record.revision,
                )?;
                self.retention = Some(record.clone());
            }
        }
        self.event_cut = EventCut::after(event.sequence);
        Ok(())
    }

    /// Last event sequence this projection includes.
    #[must_use]
    pub const fn event_cut(&self) -> EventCut {
        self.event_cut
    }

    /// All objectives by id.
    #[must_use]
    pub const fn objectives(&self) -> &BTreeMap<ObjectiveId, ObjectiveRecord> {
        &self.objectives
    }

    /// One objective by id.
    #[must_use]
    pub fn objective(&self, id: ObjectiveId) -> Option<&ObjectiveRecord> {
        self.objectives.get(&id)
    }

    /// All runs by id.
    #[must_use]
    pub const fn runs(&self) -> &BTreeMap<RunId, RunRecord> {
        &self.runs
    }

    /// One run by id.
    #[must_use]
    pub fn run(&self, id: RunId) -> Option<&RunRecord> {
        self.runs.get(&id)
    }

    /// All work sessions by id.
    #[must_use]
    pub const fn work_sessions(&self) -> &BTreeMap<WorkSessionId, WorkSessionRecord> {
        &self.work_sessions
    }

    /// One work session by id.
    #[must_use]
    pub fn work_session(&self, id: WorkSessionId) -> Option<&WorkSessionRecord> {
        self.work_sessions.get(&id)
    }

    /// All bindings by id, active and ended alike.
    #[must_use]
    pub const fn bindings(&self) -> &BTreeMap<BindingId, BindingRecord> {
        &self.bindings
    }

    /// One binding by id.
    #[must_use]
    pub fn binding(&self, id: BindingId) -> Option<&BindingRecord> {
        self.bindings.get(&id)
    }

    /// All signals by id.
    #[must_use]
    pub const fn signals(&self) -> &BTreeMap<SignalId, SignalRecord> {
        &self.signals
    }

    /// One signal by id.
    #[must_use]
    pub fn signal(&self, id: SignalId) -> Option<&SignalRecord> {
        self.signals.get(&id)
    }

    /// The retention policy, once set.
    #[must_use]
    pub const fn retention(&self) -> Option<&RetentionRecord> {
        self.retention.as_ref()
    }

    /// The current revision of the named object, or [`Error::NotFound`].
    pub(crate) fn revision_of(&self, object: &ObjectRef) -> Result<ObjectRevision, Error> {
        let raw = object.id_bytes();
        let revision = match object.kind() {
            ObjectKind::Objective => self
                .objectives
                .get(&ObjectiveId::from_slice(raw)?)
                .map(|record| record.revision),
            ObjectKind::Run => self
                .runs
                .get(&RunId::from_slice(raw)?)
                .map(|record| record.revision),
            ObjectKind::WorkSession => self
                .work_sessions
                .get(&WorkSessionId::from_slice(raw)?)
                .map(|record| record.revision),
            ObjectKind::Binding => self
                .bindings
                .get(&BindingId::from_slice(raw)?)
                .map(|record| record.revision),
            ObjectKind::Signal => self
                .signals
                .get(&SignalId::from_slice(raw)?)
                .map(|record| record.revision),
            ObjectKind::Admin => self
                .retention
                .as_ref()
                .filter(|_| *object == ObjectRef::retention())
                .map(|record| record.revision),
            ObjectKind::Artifact
            | ObjectKind::Operation
            | ObjectKind::Evidence
            | ObjectKind::ArtifactManifest => None,
        };
        revision.ok_or_else(|| Error::NotFound {
            object: object.kind().as_str(),
            id: object.id_hex(),
        })
    }

    /// Whether any state created by an operation of this kind and id remains.
    pub(crate) fn contains(&self, kind: ObjectKind, id: &[u8; 16]) -> Result<bool, Error> {
        let present = match kind {
            ObjectKind::Objective => self.objectives.contains_key(&ObjectiveId::from_slice(id)?),
            ObjectKind::Run => self.runs.contains_key(&RunId::from_slice(id)?),
            ObjectKind::WorkSession => self
                .work_sessions
                .contains_key(&WorkSessionId::from_slice(id)?),
            ObjectKind::Binding => self.bindings.contains_key(&BindingId::from_slice(id)?),
            ObjectKind::Signal => self.signals.contains_key(&SignalId::from_slice(id)?),
            ObjectKind::Admin => {
                self.retention.is_some() && id == &crate::command::RETENTION_OBJECT_ID
            }
            ObjectKind::Artifact
            | ObjectKind::Operation
            | ObjectKind::Evidence
            | ObjectKind::ArtifactManifest => false,
        };
        Ok(present)
    }
}

fn next_revision(previous: Option<ObjectRevision>) -> Result<ObjectRevision, Error> {
    previous.map_or(Ok(ObjectRevision::ONE), ObjectRevision::next)
}

fn check_revision(
    object: &'static str,
    id: &str,
    expected: ObjectRevision,
    actual: ObjectRevision,
) -> Result<(), Error> {
    if expected == actual {
        Ok(())
    } else {
        Err(Error::Corrupt(format!(
            "{object} {id} revision {actual} does not follow {expected}"
        )))
    }
}
