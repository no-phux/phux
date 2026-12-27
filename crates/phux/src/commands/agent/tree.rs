//! `phux agent tree open|publish|snapshot|follow`: the CLI over the
//! `AccessibilityTree` resource (`docs/resource-kinds.md`).
//!
//! - `open` takes the **parent pane**, the Terminal the producer runs in,
//!   and names the application the tree mirrors.
//! - `publish` replaces the tree's document from a file or stdin.
//! - `snapshot` prints the newest document and exits.
//! - `follow` prints every document as it arrives; `--until TEXT` exits as
//!   soon as a document contains `TEXT`, which is `phux wait` for an app.
//! - `click` activates one node (`click`).

use crate::commands::Refused;

mod app_run;
pub(crate) mod click;
mod page;
mod print;
mod surface;

pub(crate) use app_run::AppAction;
pub(crate) use page::PageAction;
pub(crate) use page::parse_key;
pub(crate) use print::print_document;
pub(crate) use surface::SurfaceAction;

#[derive(Debug, usage::Subcommands)]
pub(crate) enum TreeAction {
    /// Open a tree for a program of yours
    #[usage(hide)]
    Open(Refused),
    /// Replace a tree
    #[usage(hide)]
    Publish(Refused),
    /// Print the tree's newest document, control characters shown as signs
    Snapshot {
        /// The tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// The controls of a running application
    #[usage(hide)]
    Mirror(Refused),
    /// Activate one element by node, not pixel: `--node ID` or `--name TEXT`
    Click {
        #[usage(flatten)]
        args: click::ClickArgs,
    },
    /// Print every document as it arrives
    Follow {
        /// The tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Stop as soon as a document contains this text.
        #[usage(long, value_name = "TEXT")]
        until: Option<String>,
        /// Give up after this long. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
