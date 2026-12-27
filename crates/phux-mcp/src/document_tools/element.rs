//! `phux_click_element`: activate one node of an accessibility tree by its
//! id or name instead of a pixel, as `phux agent tree click` does.

use phux_client::tree::requests::ClickElementRequest;
use serde_json::Value;

use crate::cli_tools::typed_schema;

pub(super) const NAME: &str = "phux_click_element";

pub(super) fn schema_entry() -> Value {
    typed_schema::<ClickElementRequest>(
        NAME,
        "Click one element of an accessibility tree by node, not pixel, as `phux agent tree click`: name it by `node` (the `id` phux_tree_snapshot shows on each node) or by `name` (title or description, ignoring case; an exact name beats a substring) with an optional `role`. Several equal matches are an error listing their ids. The tree's producer presses the element (macOS AXPress, AT-SPI DoAction, a DevTools click on a page element); when the tree refuses input, or with `pixel`, the element's centre is clicked on the window surface beside it. Confirm with phux_tree_wait. Needs the owner socket or an `input@<control>` grant for the tree (and the surface on the pixel path). Not read-only, and destructive. Returns the node and `path` semantic or pixel.",
    )
}
