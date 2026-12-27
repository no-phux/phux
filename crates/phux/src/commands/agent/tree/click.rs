//! `phux agent tree click TREE --node ID | --name TEXT [--role ROLE]`:
//! activate one element of an accessibility tree by node instead of pixel
//! (`docs/resource-kinds.md#agents-clicking-elements`). The finding, the
//! semantic intent and the pixel fallback live in
//! `phux_client::tree::element`, shared with the MCP `phux_click_element`.

use phux_client::tree::element::Selector;

use crate::commands::json_err;
use crate::exit_codes::EXIT_USAGE;

/// `tree click`'s arguments.
#[derive(Debug, usage::Args)]
pub(crate) struct ClickArgs {
    /// The tree.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// The node's `id`, as the tree document gives it.
    #[usage(long, value_name = "ID")]
    node: Option<String>,
    /// The node whose name (title or description) is TEXT, ignoring case;
    /// an exact name beats a substring.
    #[usage(long, value_name = "TEXT")]
    name: Option<String>,
    /// With `--name`, only nodes of this role (`AXButton`, `push button`).
    #[usage(long, value_name = "ROLE", requires("--name"))]
    role: Option<String>,
    /// Click the node's centre on the app's window surface beside the tree,
    /// skipping the producer's semantic action.
    #[usage(long)]
    pixel: bool,
    /// After the click, wait until a tree document contains this text.
    #[usage(long, value_name = "TEXT")]
    wait_until: Option<String>,
    /// Give up waiting after this long. A bare number is seconds.
    #[usage(long, value_name = "DURATION", requires("--wait-until"))]
    timeout: Option<crate::commands::duration::DurationArg>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

impl ClickArgs {
    /// Which element is meant.
    pub(crate) fn selector(&self) -> Result<Selector<'_>, json_err::Refusal> {
        match (&self.node, &self.name) {
            (Some(id), None) => Ok(Selector::Id(id)),
            (None, Some(name)) => Ok(Selector::Name {
                name,
                role: self.role.as_deref(),
            }),
            _ => Err(json_err::Refusal::new(
                json_err::codes::USAGE_ERROR,
                "name exactly one of `--node ID` or `--name TEXT`",
                "`phux agent tree snapshot TREE` shows each node's id and title",
                EXIT_USAGE,
            )),
        }
    }

    /// Whether nothing is asked for beside the press itself.
    pub(crate) const fn is_only_a_click(&self) -> bool {
        !self.pixel && self.wait_until.is_none()
    }
}
