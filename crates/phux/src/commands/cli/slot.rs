//! `phux slot`: several panes stacked in one layout slot.

use crate::commands::SpawnSplit;
use usage::{Args, Subcommands};

/// Stack several panes in one slot, one shown at a time
///
/// A slot shows one of its panes and keeps the others running at its size,
/// so switching never reflows. Attached clients switch what they show with
/// their own keys; `next` and `prev` here move the slot's default, what a
/// fresh attach and older clients show.
#[derive(Debug, Args)]
#[usage(
    example = "phux slot add --to @7 @9",
    example = "phux slot next",
    example = "phux slot out --split horizontal @9"
)]
pub(crate) struct SlotArgs {
    #[usage(subcommand)]
    pub(crate) action: SlotAction,
}

/// `phux slot <action>`.
#[derive(Debug, Subcommands)]
pub(crate) enum SlotAction {
    /// Stack PANE last in the slot showing TO
    ///
    /// PANE leaves wherever it was: its own split collapses, or it leaves
    /// another slot.
    Add {
        /// The pane to stack.
        #[usage(complete = crate::commands::completers::targets)]
        pane: String,
        /// Any pane of the slot it joins.
        #[usage(long, value_name = "PANE", complete = crate::commands::completers::targets)]
        to: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Give PANE a slot of its own, split beside the one it left
    Out {
        /// The pane to take out.
        #[usage(complete = crate::commands::completers::targets)]
        pane: String,
        /// Split axis: `horizontal` stacks the panes, `vertical` places
        /// them side by side.
        #[usage(long, value_enum, default = "vertical")]
        split: SpawnSplit,
        /// Fraction left to the slot; strictly between 0 and 1.
        #[usage(
            long,
            default = "0.5",
            default_value_t = 0.5,
            validate = "float(value) > 0 && float(value) < 1",
            validate_error = "ratio must be finite and strictly between 0 and 1"
        )]
        ratio: f32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Make the slot's next pane its default
    Next {
        /// Any pane of the slot; `.` for the focused pane.
        #[usage(default = ".", complete = crate::commands::completers::targets)]
        pane: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Make the slot's previous pane its default
    Prev {
        /// Any pane of the slot; `.` for the focused pane.
        #[usage(default = ".", complete = crate::commands::completers::targets)]
        pane: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
