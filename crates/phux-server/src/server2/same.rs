//! The creator contract's small values as the wire has them.

use phux_core::block::Caller;
use phux_protocol::v2 as wire;
use phux_resource::creator as core;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A record of one side as the other's. They are the same JSON.
pub(super) fn record<T: DeserializeOwned>(record: &impl Serialize) -> Option<T> {
    let record = serde_json::to_value(record).ok()?;
    serde_json::from_value(record).ok()
}

pub(super) fn size(size: core::Size) -> wire::Size {
    let unit = match size.unit {
        core::SizeUnit::None => wire::SizeUnit::None,
        core::SizeUnit::Cells => wire::SizeUnit::Cells,
        core::SizeUnit::Pixels => wire::SizeUnit::Pixels,
    };
    wire::Size {
        width: size.width,
        height: size.height,
        unit: unit.into(),
        cell: size.cell,
    }
}

/// `None` for a unit this build does not know.
pub(super) fn size_of(size: &wire::Size) -> Option<core::Size> {
    let unit = match size.unit.known()? {
        wire::SizeUnit::None => core::SizeUnit::None,
        wire::SizeUnit::Cells => core::SizeUnit::Cells,
        wire::SizeUnit::Pixels => core::SizeUnit::Pixels,
    };
    Some(core::Size {
        width: size.width,
        height: size.height,
        unit,
        cell: size.cell,
    })
}

pub(super) const fn act(act: wire::Act) -> core::InputAct {
    match act {
        wire::Act::Pasted => core::InputAct::Pasted,
        wire::Act::Pointer => core::InputAct::Pointer,
        wire::Act::Focus => core::InputAct::Focus,
        wire::Act::Program => core::InputAct::Program,
        wire::Act::Typed | wire::Act::Other(_) => core::InputAct::Typed,
    }
}

pub(super) fn status(status: &core::Status) -> wire::Status {
    let activity = match status.activity {
        core::Activity::Idle => wire::Activity::Idle,
        core::Activity::Working => wire::Activity::Working,
        core::Activity::NeedsYou => wire::Activity::NeedsYou,
        core::Activity::Done => wire::Activity::Done,
        core::Activity::Unknown => wire::Activity::Unknown,
    };
    let directory = status.directory.as_ref();
    let progress = status.progress.map(|progress| wire::Progress {
        done: progress.done,
        total: progress.total,
    });
    wire::Status {
        title: status.title.clone(),
        activity: activity.into(),
        directory: directory.map(|path| path.to_string_lossy().into_owned()),
        progress: progress.map(Into::into),
        note: status.note.clone(),
        agent: status.agent.clone(),
        occupant: status.occupant.as_ref().and_then(record),
    }
}

/// Who a caller is, as the wire has it.
pub(super) fn attribution(caller: &Caller) -> Option<wire::Kept<wire::Attribution>> {
    let who = serde_json::to_value(caller.attribution()).ok()?;
    serde_json::from_value(who).ok()
}
