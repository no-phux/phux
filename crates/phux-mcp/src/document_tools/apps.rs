//! The application tools (`docs/resource-kinds.md#applications`):
//! `phux_app_open` spawns a pane running `phux agent app run`, as
//! `phux spawn --app` does, and returns the pane with the documents its
//! helper opened; `phux_app_close` kills that pane, which quits the app.

use std::time::Duration;

use phux_client::agent::document::V1;
use phux_client::app::{
    APP_DOCUMENTS, AppCloseRequest, AppOpenDocument, AppOpenRequest, AppSpec, documents_under,
    helper_argv, pane_refusal,
};
use phux_client::selector::format_terminal_id;
use phux_protocol::ids::ResourceId;
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, ToolSpec, socket_arg, transport_error};

/// How long `phux_app_open` waits for the app's documents.
const DOCUMENTS_WAIT: Duration = Duration::from_secs(20);

/// The application tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::in_process("phux_app_open", open_schema, |args| Box::pin(open(args))),
    ToolSpec::in_process("phux_app_close", close_schema, |args| Box::pin(close(args))),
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

/// Kill the app's pane, as a confirmed `phux_kill` of it.
async fn close(args: &Value) -> Result<Value, ToolError> {
    typed_args::<AppCloseRequest>(args)?;
    let mut kill = json!({ "target": args["pane"], "confirm": true });
    if let Some(socket) = args.get("socket") {
        kill["socket"] = socket.clone();
    }
    crate::tools::phux_kill(&kill).await
}

async fn open(args: &Value) -> Result<Value, ToolError> {
    let AppOpenRequest {
        name,
        browser,
        url,
        headless,
        satellite,
        ..
    } = typed_args(args)?;
    let browser = browser.unwrap_or(false) || url.is_some();
    let headless = headless.unwrap_or(false);
    let spec = AppSpec {
        name: &name,
        browser: browser.then(|| url.as_deref().unwrap_or("about:blank")),
        headless,
    };
    // A satellite's panes are its own: whether they can capture is its to
    // say, and its servers put their own `phux` on their panes' PATH.
    let program = if satellite.is_some() {
        "phux".to_owned()
    } else {
        if let Some(refusal) = pane_refusal(&spec) {
            return Err(ToolError::new(refusal));
        }
        crate::cli_adapter::phux_program()
            .to_string_lossy()
            .into_owned()
    };
    let helper = helper_argv(&program, spec);
    let mut spawn = json!({ "command": helper });
    for key in ["target", "satellite", "socket"] {
        if let Some(value) = args.get(key) {
            spawn[key] = value.clone();
        }
    }
    let spawned = crate::pane_tools::spawn(&spawn).await?;
    let id = spawned["terminal_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .ok_or_else(|| ToolError::new("the spawn returned no pane"))?;
    let host = spawned["satellite"].as_str().map(str::to_owned);
    let pane = host.clone().map_or_else(
        || ResourceId::local(id),
        |host| ResourceId::satellite(host, id),
    );
    let socket = socket_arg(args)?;
    let documents = documents_under(&socket, &pane, APP_DOCUMENTS, DOCUMENTS_WAIT)
        .await
        .map_err(|err| transport_error(&err, &socket, "app open"))?
        .ok_or_else(|| {
            ToolError::new(
                "the app pane exited before it opened any document; run `phux agent app run NAME` inside a pane to see why",
            )
        })?;
    Ok(json!(AppOpenDocument {
        schema_version: V1,
        terminal_id: id,
        satellite: host,
        replayed: spawned["replayed"].as_bool().unwrap_or(false),
        pane: format_terminal_id(&pane),
        documents,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A satellite decides for itself: the local macOS refusal never runs,
    /// so the call gets as far as the (here missing) server.
    #[test]
    fn a_satellite_app_is_not_refused_here() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("none.sock");
        let args = json!({ "name": "TextEdit", "satellite": "lease", "socket": socket });
        let Err(err) = runtime.block_on(open(&args)) else {
            panic!("no server answered, yet the open succeeded");
        };
        assert!(!err.to_string().contains("cannot capture"), "{err}");
        Ok(())
    }
}
