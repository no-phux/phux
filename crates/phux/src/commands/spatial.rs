//! Existing-pane layout edits over the shared L3 workspace envelope.
//!
//! These verbs never spawn a Terminal. `insert-pane` requires a Terminal that
//! already exists in the same session but is not yet present in its persisted
//! layout; implicit spawn-and-place remains a separate placement concern. All
//! selectors must resolve to exactly one local Terminal. The resulting
//! metadata write changes topology only: attached clients preserve their own
//! focus while reconciling it.
//!
//! Resolution, planning, execution, and the refusal vocabulary live in
//! [`phux_client::spatial`], the one implementation the MCP spatial tools
//! also call; this file parses nothing but the CLI's own flags and reports.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::spatial::{SpatialError, SpatialOp, SpatialOutcome};

use crate::commands::attach::far;
use crate::commands::json_err::Refusal;
use crate::commands::{SpawnSplit, ctx};

pub(crate) use phux_client::spatial::Direction;

impl From<SpawnSplit> for Direction {
    fn from(split: SpawnSplit) -> Self {
        match split {
            SpawnSplit::Horizontal => Self::Horizontal,
            SpawnSplit::Vertical => Self::Vertical,
        }
    }
}

/// Insert an already-created pane beside `target`.
pub(crate) fn insert_pane(
    args: crate::commands::InsertPaneArgs,
    socket: Option<PathBuf>,
) -> ExitCode {
    run(
        SpatialOp::Insert {
            target: args.target,
            new_pane: args.new_pane,
            direction: args.split.into(),
            ratio: args.ratio,
        },
        args.json,
        socket,
    )
}

/// `phux mv SOURCE DEST`: a membership move when DEST names a session
/// ([`crate::commands::org::run_move_into_session`]), else a placement
/// beside the pane DEST names, across sessions when it lives elsewhere.
pub(crate) fn mv(args: crate::commands::MvArgs, socket: Option<PathBuf>) -> ExitCode {
    let (source, dest, json) = (args.source, args.dest, args.json);
    match crate::commands::org::classify_dest(&dest, socket.as_deref()) {
        crate::commands::org::MoveDest::Session => {
            crate::commands::org::run_move_into_session(&source, &dest, json, socket)
        }
        crate::commands::org::MoveDest::Pane => run(
            SpatialOp::Move {
                source,
                target: dest,
                direction: args.split.into(),
                ratio: args.ratio,
            },
            json,
            socket,
        ),
    }
}

/// Exchange two existing pane leaves in one session layout.
pub(crate) fn swap_pane(args: crate::commands::SwapPaneArgs, socket: Option<PathBuf>) -> ExitCode {
    run(
        SpatialOp::Swap {
            first: args.first,
            second: args.second,
        },
        args.json,
        socket,
    )
}

/// `phux slot add|out|next|prev`: a slot tab edit through the same path.
pub(crate) fn slot(args: crate::commands::SlotArgs, socket: Option<PathBuf>) -> ExitCode {
    use crate::commands::SlotAction;
    let (operation, json) = match args.action {
        SlotAction::Add { pane, to, json } => (SpatialOp::SlotAdd { pane, to }, json),
        SlotAction::Out {
            pane,
            split,
            ratio,
            json,
        } => (
            SpatialOp::SlotOut {
                pane,
                direction: split.into(),
                ratio,
            },
            json,
        ),
        SlotAction::Next { pane, json } => (SpatialOp::SlotStep { pane, delta: 1 }, json),
        SlotAction::Prev { pane, json } => (SpatialOp::SlotStep { pane, delta: -1 }, json),
    };
    run(operation, json, socket)
}

fn run(operation: SpatialOp, json: bool, socket: Option<PathBuf>) -> ExitCode {
    ctx::run_local(socket, json, |ctx| {
        let mut notices = Vec::new();
        let run = phux_client::spatial::run(ctx.socket(), operation, &mut notices);
        let result = ctx.rt.block_on(run);
        for message in &notices {
            warn!("partial results — {message}");
        }
        match result {
            Ok(outcome) => Ok(print_success(json, &outcome)),
            Err(SpatialError::Transport(err)) => Err(ctx.unreachable(&err, "layout")),
            Err(SpatialError::Refused(refusal)) => Err(Refusal::new(
                refusal.code,
                refusal.message,
                refusal.remedy,
                refusal.exit_code,
            )),
        }
    })
}

fn print_success(json: bool, outcome: &SpatialOutcome) -> ExitCode {
    if !json {
        let on = far::asked().map_or_else(String::new, |computer| format!(" on '{computer}'"));
        outln!("{}{on}", outcome.summary);
        return ExitCode::SUCCESS;
    }
    crate::output::json(&outcome.document)
}
