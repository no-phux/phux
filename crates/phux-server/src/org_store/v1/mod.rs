//! What a 1.x store holds: private copies of every record shape, converted
//! to and from `phux-core` at the edge.
//!
//! ```text
//! phux-core value ── to_row ──▶ v1 row ── serde ──▶ JSON column
//! phux-core value ◀─ from_row ─ v1 row ◀─ serde ─── JSON column
//! ```
//!
//! These names, their order and their serde attributes are the format, so
//! they may gain a field but never lose or rename one. `phux-core` may change
//! freely: only [`convert`] has to follow it. The definitions name no other
//! crate, and [`Row`] keeps any other type out of a JSON column. A type keeps
//! its old Rust name because serde puts it in the error a bad row gives.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;

mod convert;
mod key;
mod launch;
mod receipts;
mod records;

pub(crate) use key::Key;
pub(crate) use launch::{
    AgentLaunch, DocumentLaunch, LaunchSpec, ProcessLaunch, ProgramResume, ResumeToken,
    SurfaceLaunch, TerminalLaunch, TreeLaunch,
};
pub(crate) use receipts::{
    CreatePlacement, Created, InverseEdit, LaunchMode, NewResource, Op, Receipt, RecordRef, Reply,
    RevisionPin, SourcePin, TerminateMode, Undo,
};
pub(crate) use records::{
    Activation, Actor, Arrangement, ArrangementOwner, Attrs, EntryRef, EntryTarget, ExecState,
    ExitOutcome, ExitPolicy, Group, LaunchDiagnostic, LaunchStage, LayoutNode, Outcome,
    PrincipalId, ProcIdentity, Provenance, Resource, ResourceKind, Session, SessionLifetime,
    SessionProject, SplitDir,
};

/// What `PRAGMA user_version` says in every 1.x store there is.
pub(crate) const SCHEMA_VERSION: i64 = 1;

/// Decode a row's JSON with `serde_json`'s recursion limit off: each split
/// costs two levels, and 1.x stored windows of any depth. The file is this
/// user's own, never a peer's.
pub(crate) fn decode_row<R: Row>(text: &str) -> Result<R, serde_json::Error> {
    let mut de = serde_json::Deserializer::from_str(text);
    de.disable_recursion_limit();
    let row = R::deserialize(&mut de)?;
    de.end()?;
    Ok(row)
}

/// A value of the running program, and the one shape 1.x stores it in.
pub(crate) trait Stored: Sized {
    /// The stored shape.
    type Row;

    /// The shape to write.
    fn to_row(&self) -> Self::Row;

    /// The value a decoded shape stands for.
    fn from_row(row: Self::Row) -> Self;
}

/// A type the store may write to a JSON column: one of the four record kinds.
pub(crate) trait Row: Serialize + DeserializeOwned {}
impl Row for Session {}
impl Row for Resource {}
impl Row for Arrangement {}
impl Row for Receipt {}

/// Values stored as themselves.
macro_rules! stored_plain {
    ($($plain:ty),+ $(,)?) => {$(
        impl Stored for $plain {
            type Row = Self;
            fn to_row(&self) -> Self {
                self.clone()
            }
            fn from_row(row: Self) -> Self {
                row
            }
        }
    )+};
}
stored_plain!(
    bool,
    u8,
    u16,
    u32,
    u64,
    i32,
    f32,
    [u8; 16],
    String,
    PathBuf,
    BTreeMap<String, String>,
    serde_json::Value,
);

impl<T: Stored> Stored for Option<T> {
    type Row = Option<T::Row>;
    fn to_row(&self) -> Self::Row {
        self.as_ref().map(T::to_row)
    }
    fn from_row(row: Self::Row) -> Self {
        row.map(T::from_row)
    }
}

impl<T: Stored> Stored for Box<T> {
    type Row = Box<T::Row>;
    fn to_row(&self) -> Self::Row {
        Box::new((**self).to_row())
    }
    fn from_row(row: Self::Row) -> Self {
        Self::new(T::from_row(*row))
    }
}

impl<T: Stored> Stored for Vec<T> {
    type Row = Vec<T::Row>;
    fn to_row(&self) -> Self::Row {
        self.iter().map(T::to_row).collect()
    }
    fn from_row(row: Self::Row) -> Self {
        row.into_iter().map(T::from_row).collect()
    }
}

impl<T: Stored> Stored for VecDeque<T> {
    type Row = VecDeque<T::Row>;
    fn to_row(&self) -> Self::Row {
        self.iter().map(T::to_row).collect()
    }
    fn from_row(row: Self::Row) -> Self {
        row.into_iter().map(T::from_row).collect()
    }
}

impl<A: Stored, B: Stored> Stored for (A, B) {
    type Row = (A::Row, B::Row);
    fn to_row(&self) -> Self::Row {
        (self.0.to_row(), self.1.to_row())
    }
    fn from_row(row: Self::Row) -> Self {
        (A::from_row(row.0), B::from_row(row.1))
    }
}

/// `stored_struct!(core::Type => row::Type { every, field })`: a struct whose
/// fields have the same names on both sides. When the running program renames
/// one, write that impl by hand; the row does not change.
macro_rules! stored_struct {
    ($($live:ty => $row:path { $($field:ident),+ $(,)? })+) => {$(
        impl $crate::org_store::v1::Stored for $live {
            type Row = $row;
            fn to_row(&self) -> Self::Row {
                let Self { $($field),+ } = self;
                $row { $($field: $crate::org_store::v1::Stored::to_row($field)),+ }
            }
            fn from_row(row: Self::Row) -> Self {
                let $row { $($field),+ } = row;
                Self { $($field: $crate::org_store::v1::Stored::from_row($field)),+ }
            }
        }
    )+};
}

/// As [`stored_struct`], for an enum: `Unit`, `Tuple(value)` or
/// `Fields { every, field }`.
macro_rules! stored_enum {
    ($($live:ty => $row:ident { $(
        $variant:ident $(($value:ident))? $({ $($field:ident),+ $(,)? })?
    ),+ $(,)? })+) => {$(
        impl $crate::org_store::v1::Stored for $live {
            type Row = row::$row;
            fn to_row(&self) -> Self::Row {
                match self {$(
                    Self::$variant { $(0: $value)? $($($field),+)? } => row::$row::$variant {
                        $(0: $crate::org_store::v1::Stored::to_row($value))?
                        $($($field: $crate::org_store::v1::Stored::to_row($field)),+)?
                    },
                )+}
            }
            fn from_row(row: Self::Row) -> Self {
                match row {$(
                    row::$row::$variant { $(0: $value)? $($($field),+)? } => Self::$variant {
                        $(0: $crate::org_store::v1::Stored::from_row($value))?
                        $($($field: $crate::org_store::v1::Stored::from_row($field)),+)?
                    },
                )+}
            }
        }
    )+};
}
pub(crate) use {stored_enum, stored_struct};

#[cfg(test)]
pub(crate) mod tests;
