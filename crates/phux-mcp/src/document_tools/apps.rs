//! The application tools (`docs/resource-kinds.md#applications`):
//! `phux_app_open` spawns a pane running `phux agent app run`, as
//! `phux spawn --app` does, and returns the pane with the documents its
//! helper opened; `phux_app_close` kills that pane, which quits the app.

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
        "Launch an application as resources: a new pane runs `phux agent app run`, which launches the app, mirrors it into documents under the pane (a browser page with control `page`; else a window surface with control `window` and the app's accessibility tree), and quits the app when the pane is killed. `name` is a macOS app name, a Linux command or `.desktop` id, or with `browser` the browser (`chrome`, `chromium`, or a path), opened on `url` (default about:blank) with a fresh profile; `headless` keeps the app off the person's screen: a browser draws nothing on screen, or on Linux any other app runs in its own headless sway display (mirrored whole as a surface with control `display`, ended with the app). Returns the pane and the documents opened within 20 s; read them with phux_tree_snapshot or phux_surface_snapshot, and close with phux_app_close. Input to the documents needs the owner socket or an `input@CLASS` grant. With `satellite`, the app runs on that machine and `pane` is `HOST/@N` (a macOS lease's server holds the grants). On a local macOS pane a non-browser app is refused, because a pane holds no Screen Recording or Accessibility grant: ask the person to run `phux agent app run NAME --pane @N` in a terminal that has both grants, or use a satellite.",
    )
}

fn close_schema() -> Value {
    typed_schema::<AppCloseRequest>(
        "phux_app_close",
        "Close an application phux_app_open launched: kill its pane, which quits the app (only the instance its helper launched) and closes its documents. Requires confirm=true.",
    )
}
