//! Organization value types: outcomes, live targets, launch specs, filters, moves, and arrangement documents.

use super::{
    ActivationId, ResourceId, ResourceKey, Revision, ServerInstance, SessionKey, SplitDirection,
    WorkspaceKey,
};

/// How an activation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Outcome {
    /// The process exited with this status.
    Exited(i32),
    /// The process was ended by this signal.
    Signaled(i32),
    /// The server did not observe the end (it ended while no server ran).
    Unobserved,
    /// An outcome tag this build does not define, from a newer server; the
    /// bytes after it are skipped.
    Unknown(u8),
}

pub(super) const OUTCOME_EXITED: u8 = 0;

pub(super) const OUTCOME_SIGNALED: u8 = 1;

pub(super) const OUTCOME_UNOBSERVED: u8 = 2;

/// The current execution of a resource, as a kind operation addresses it: a
/// stale activation fails before any effect.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LiveTarget {
    /// The live handle.
    pub resource: ResourceId,
    /// The server instance whose id space `resource` belongs to.
    pub instance: ServerInstance,
    /// The activation the caller means.
    pub activation: ActivationId,
}

/// Presentation committed with resource membership and launch intent.
#[derive(Debug, Clone, PartialEq)]
pub enum CreatePlacement {
    /// Append a new unnamed group; does not change client focus.
    NewGroup,
    /// Split one stable entry only while it still shows the observed execution.
    Beside {
        /// Stable entry id.
        entry: [u8; 16],
        /// Durable anchor resource.
        resource: ResourceKey,
        /// Anchor's execution incarnation.
        instance: ServerInstance,
        /// Anchor's activation.
        activation: ActivationId,
        /// Split axis.
        dir: SplitDirection,
        /// Fraction kept by the anchor, strictly between zero and one.
        ratio: f32,
    },
}

/// How a resource's execution starts and restarts. Kind-specific; a
/// Terminal reads every field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct LaunchSpec {
    /// Argv; empty = the default shell.
    pub command: Vec<String>,
    /// Working directory.
    pub cwd: Option<String>,
    /// Environment pairs, in order.
    pub env: Vec<(String, String)>,
    /// `TERM` override.
    pub term: Option<String>,
    /// Kind-specific restore record, e.g. the agent conversation a
    /// relaunched Terminal resumes.
    pub restore: Option<Vec<u8>>,
    /// The `(cols, rows)` a Terminal starts at, so its program never draws
    /// for the host's default grid first. `None` leaves it to the host.
    pub size: Option<(u16, u16)>,
}

impl LaunchSpec {
    /// A launch of `command` (empty = the default shell).
    #[must_use]
    pub const fn new(command: Vec<String>) -> Self {
        Self {
            command,
            cwd: None,
            env: Vec::new(),
            term: None,
            restore: None,
            size: None,
        }
    }

    builder_setters! {
        fn with_cwd(cwd: Option<String>) => cwd;
    }

    /// Builder setter for [`Self::env`].
    #[must_use]
    pub fn with_env(mut self, env: Vec<(String, String)>) -> Self {
        self.env = env;
        self
    }

    builder_setters! {
        fn with_term(term: Option<String>) => term;
        fn with_restore(restore: Option<Vec<u8>>) => restore;
        const fn with_size(size: Option<(u16, u16)>) => size;
    }

    /// Check a headless launch without consulting the host filesystem.
    ///
    /// # Errors
    /// Requires explicit absolute paths and refuses terminal-only options.
    pub fn validate_process(&self) -> Result<(), String> {
        self.validate_command()?;
        if self.term.is_some() || self.restore.is_some() || self.size.is_some() {
            return Err("processes cannot use terminal settings or restore records".into());
        }
        if self.cwd.is_none()
            || !self
                .command
                .first()
                .is_some_and(|s| std::path::Path::new(s).is_absolute())
        {
            return Err("processes require an absolute program and working directory".into());
        }
        Ok(())
    }

    /// Validate terminal launch values without filesystem or authority checks.
    /// Empty command selects the default shell. Paths use the executing OS's
    /// absolute-path rules; existence and enterability belong to the host.
    ///
    /// # Errors
    /// Oversized lists, invalid argv/cwd or environment overrides of private
    /// routing/bootstrap variables.
    pub fn validate_terminal(&self) -> Result<(), String> {
        self.validate_command()
    }

    fn validate_command(&self) -> Result<(), String> {
        if self.command.first().is_some_and(String::is_empty) {
            return Err("argv[0] must not be empty".into());
        }
        if self
            .cwd
            .as_ref()
            .is_some_and(|cwd| !std::path::Path::new(cwd).is_absolute())
        {
            return Err("cwd must be an absolute directory on the executing server".into());
        }
        if self.command.len() > super::MAX_LAUNCH_LIST || self.env.len() > super::MAX_LAUNCH_LIST {
            return Err("argv and env are limited to 256 items".into());
        }
        if self
            .command
            .iter()
            .chain(self.cwd.iter())
            .any(|value| value.contains('\0'))
        {
            return Err("argv and cwd must not contain NUL".into());
        }
        for (key, value) in &self.env {
            if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
                return Err("invalid environment key or value".into());
            }
            if key.starts_with("PHUX_") || key == "TERM" {
                return Err("PHUX_ and TERM environment variables are server-owned".into());
            }
        }
        Ok(())
    }
}

/// Which records a `GET_ORGANIZATION` page lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum OrgFilter {
    /// Every session and resource the caller inventories.
    #[default]
    All,
    /// One session and its members.
    Session(SessionKey),
    /// One exact durable resource and its current session; requires
    /// `DURABLE_RESOURCE_INSPECTION`. Absence includes records outside scope.
    Resource(ResourceKey),
    /// The sessions one workspace links.
    Workspace(WorkspaceKey),
    /// Intake: the designated Intake session and sessions awaiting
    /// organization, with their members.
    Intake,
}

pub(super) const FILTER_ALL: u8 = 0;

pub(super) const FILTER_SESSION: u8 = 1;

pub(super) const FILTER_WORKSPACE: u8 = 2;

pub(super) const FILTER_INTAKE: u8 = 3;

pub(super) const FILTER_RESOURCE: u8 = 4;

/// One resource of a `RESOURCE_MOVE_MANY` batch, with the source session
/// revision the caller saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MoveItem {
    /// The resource to move.
    pub resource: ResourceKey,
    /// Its current session.
    pub from: SessionKey,
    /// The source session's expected revision.
    pub from_expected: Revision,
}

/// One record's revision: a commit's resulting revision, or a revision an
/// undo expects to still hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecordRevision {
    /// The record's key bytes (a session, resource, arrangement, or
    /// workspace key; keys are unique across kinds per authority).
    pub key: [u8; 16],
    /// The revision.
    pub revision: Revision,
}

/// The record an arrangement belongs to. On the wire: a `SESSION` field or a
/// `WORKSPACE` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ArrangementOwner {
    /// A session's arrangement; it may name only that session's members.
    Session(SessionKey),
    /// A workspace's arrangement.
    Workspace(WorkspaceKey),
}

/// A leaf of an arrangement: one presented entry of one target.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryRef {
    /// Random id of this entry, stable while the entry exists.
    pub entry: [u8; 16],
    /// What it shows.
    pub target: EntryTarget,
    /// The slot's other tabs in strip order, this entry excluded
    /// (`features_ext.SLOT_TABS`); a tab has none of its own. Trailing on
    /// the leaf record and written only when present, so an older peer
    /// skips them and sees the default tab alone.
    pub tabs: Vec<Self>,
    /// Where this entry, the slot's default tab, sits among `tabs`.
    pub shown_at: u16,
}

impl EntryRef {
    /// An entry showing `target`, alone in its slot.
    #[must_use]
    pub const fn new(entry: [u8; 16], target: EntryTarget) -> Self {
        Self {
            entry,
            target,
            tabs: Vec::new(),
            shown_at: 0,
        }
    }
}

/// What an arrangement entry shows. Only a [`Self::Member`] is checked
/// against the owning session's members.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntryTarget {
    /// A resource record of this authority, by key.
    Member(ResourceKey),
    /// A resource a federation satellite serves, by its satellite-local id.
    Satellite {
        /// The satellite host token, 1..=255 bytes.
        host: crate::ids::SatelliteHost,
        /// The satellite-local resource id.
        id: u32,
    },
}

pub(super) const TARGET_MEMBER: u8 = 0;

pub(super) const TARGET_SATELLITE: u8 = 1;

/// Most bytes in a satellite entry's host token.
pub(super) const MAX_ENTRY_HOST_BYTES: usize = 255;

/// A node of an arrangement group's split tree.
#[derive(Debug, Clone, PartialEq)]
pub enum ArrangementNode {
    /// One entry.
    Leaf(EntryRef),
    /// Two children sharing the parent's rectangle.
    Split {
        /// The split axis.
        dir: SplitDirection,
        /// Fraction given to `first`, in the open interval `(0, 1)`.
        ratio: f32,
        /// Left or top child.
        first: Box<Self>,
        /// Right or bottom child.
        second: Box<Self>,
    },
}

/// One group of an arrangement (a tab): a name and one split tree.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrangementGroup {
    /// Random id of the group, stable while it exists.
    pub id: [u8; 16],
    /// Display name, at most 256 bytes.
    pub name: Option<String>,
    /// The split tree.
    pub tree: ArrangementNode,
    /// Locked against close (`features_ext.TAB_LOCK`): written as a trailing
    /// byte only when set, so an older peer skips it and an unlocked group
    /// encodes as it always did.
    pub locked: bool,
}

impl ArrangementGroup {
    /// An unlocked group.
    #[must_use]
    pub const fn new(id: [u8; 16], name: Option<String>, tree: ArrangementNode) -> Self {
        Self {
            id,
            name,
            tree,
            locked: false,
        }
    }
}

/// A presentation of resources: ordered groups, each one split tree whose
/// leaves name resources by key. Encoded at most 64 KiB.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArrangementDoc {
    /// The groups, in display order.
    pub groups: Vec<ArrangementGroup>,
}

impl ArrangementDoc {
    /// Validate the complete encoded shape against the wire's size and depth bounds.
    /// Server-generated incremental edits must pass this before durable commitment too.
    ///
    /// # Errors
    /// Any arrangement the ordinary wire decoder would refuse.
    pub fn validate_wire(&self) -> Result<(), super::DecodeError> {
        let mut bytes = bytes::BytesMut::new();
        super::arrangement::encode_arrangement_doc(self, &mut super::Encoder::new(&mut bytes));
        super::arrangement::decode_arrangement_doc(&bytes).map(|_| ())
    }
}
