//! The application tools: `phux_app_open` opens an application as a tile, as
//! `phux spawn --app` does, and `phux_app_close` closes it.

use phux_client::app::{AppCloseRequest, AppOpenRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The application tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_app_open", open_schema),
    ToolSpec::verb("phux_app_close", close_schema),
];

fn open_schema() -> Value {
    typed_schema::<AppOpenRequest>(
        "phux_app_open",
        "Open a program with windows as a tile, or a web page. On Linux the program gets a screen of its own that nobody sits at, and sees neither the person's screen nor their clipboard; it is not a sandbox. On a Mac its window is on the person's screen too, and phux Server needs their permission: Screen Recording to show it, Accessibility to use it. `name` is a command on Linux, a program on a Mac, or with `url` the browser (`chrome`, `chromium`, or a path). Returns the tile as `resource_id`: read it with phux_tree_snapshot or phux_surface_snapshot, use it with phux_document_click, phux_document_type and phux_document_key, and close it with phux_app_close. If it does not start, the error says why.",
    )
}

fn close_schema() -> Value {
    typed_schema::<AppCloseRequest>(
        "phux_app_close",
        "Close what phux_app_open opened, and end its program. A window that a person had open already is not closed. Requires confirm=true.",
    )
}
