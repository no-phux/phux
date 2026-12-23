//! A run's snapshot: the newest value, and nothing of those before it.
//!
//! A viewer that is slow misses the ones between. It always gets to the
//! newest, whichever it saw last.
//!
//! One snapshot is one output of one run, in the server process that began
//! it. Who may set it, and whether it is declared, is checked before it gets
//! here. Nothing here waits or wakes anybody.

use phux_core::InstanceId;
use phux_core::block::RunId;
use phux_resource::creator::{MAX_SNAPSHOT_BYTES, NewSnapshot, Refused, SnapshotValue, Tag};

#[cfg(test)]
mod tests;

/// A run's snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    run: RunId,
    began: InstanceId,
    /// Its version is 1 or more.
    value: Option<SnapshotValue>,
}

/// Which value a viewer has. The run and the server process are part of it,
/// because in another one the versions begin again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Seen {
    /// The run.
    pub run: RunId,
    /// The server process that began the snapshot. One that took it over in
    /// an upgrade keeps the name.
    pub began: InstanceId,
    /// The version of the value.
    pub version: u64,
}

impl Snapshot {
    /// One without a value for `run`, in the server process `began`.
    #[must_use]
    pub const fn new(run: RunId, began: InstanceId) -> Self {
        Self {
            run,
            began,
            value: None,
        }
    }

    /// The one another server process kept. What every viewer has seen of it
    /// still counts.
    #[must_use]
    pub const fn from_kept(run: RunId, began: InstanceId, value: Option<SnapshotValue>) -> Self {
        Self { run, began, value }
    }

    /// Replace the value whole, by one in one of `formats`. Returns its
    /// version.
    ///
    /// # Errors
    ///
    /// [`Refused`], and the value is the one it was.
    pub fn set(&mut self, value: NewSnapshot, formats: &[Tag]) -> Result<u64, Refused> {
        if !formats.contains(&value.format) {
            return Err(Refused::new(format!("it is never in {}", value.format)));
        }
        if value.body.len() > MAX_SNAPSHOT_BYTES {
            return Err(Refused::new(format!(
                "a snapshot may have {MAX_SNAPSHOT_BYTES} bytes"
            )));
        }
        let version = self.version().checked_add(1);
        let version = version.ok_or_else(|| Refused::new("the snapshot has no versions left"))?;
        self.value = Some(SnapshotValue { version, value });
        Ok(version)
    }

    fn version(&self) -> u64 {
        self.value.as_ref().map_or(0, |value| value.version)
    }

    /// The newest value.
    #[must_use]
    pub const fn value(&self) -> Option<&SnapshotValue> {
        self.value.as_ref()
    }

    /// The newest value for a viewer that has `seen` one, and what it has
    /// seen then. None when it has that already, or there is none.
    #[must_use]
    pub fn newer(&self, seen: Option<Seen>) -> Option<(&SnapshotValue, Seen)> {
        let value = self.value.as_ref()?;
        let newest = Seen {
            run: self.run,
            began: self.began,
            version: value.version,
        };
        (seen != Some(newest)).then_some((value, newest))
    }
}
