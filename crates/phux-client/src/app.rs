//! Applications as resources (`docs/resource-kinds.md#applications`).
//!
//! The argv of the pane that runs `phux agent app run`, and the documents it
//! opens under that pane: one builder for `phux spawn --app` and the MCP
//! `phux_app_open` tool.

use std::path::Path;
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::ControlClass;
use phux_protocol::wire::info::ResourceInfo;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::agent::document::V1;
use crate::attach::AttachError;
use crate::selector::format_terminal_id;

/// What one application helper launches.
#[derive(Debug, Clone, Copy)]
pub struct AppSpec<'a> {
    /// The application, or with `browser` the browser.
    pub name: &'a str,
    /// `Some(url)` launches a browser with a debugging port and opens `url`.
    pub browser: Option<&'a str>,
    /// Keep the app off screen: a browser with no window, or on Linux any
    /// other app in a private headless display.
    pub headless: bool,
}

/// `phux_app_open`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppOpenRequest {
    /// A macOS app name, a Linux command or `.desktop` id, or with `browser` the browser (`chrome`,
    /// `chromium`, or a path).
    pub name: String,
    /// Launch `name` as a browser with a debugging port and a fresh profile; implied by `url`.
    pub browser: Option<bool>,
    /// The page the browser opens. Default about:blank.
    pub url: Option<String>,
    /// Keep the app off the person's screen.
    pub headless: Option<bool>,
    /// Existing local pane beside which to place the app's pane.
    pub target: Option<String>,
    /// Run the app on this satellite (a name from `phux host ls --role satellite`), whose own
    /// panes and grants decide what can be captured.
    pub satellite: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_app_close`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppCloseRequest {
    /// The app's pane, as `phux_app_open` returned it.
    pub pane: String,
    /// Required explicit destructive-operation confirmation.
    #[schemars(extend("const" = true))]
    pub confirm: bool,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// How many documents a helper opens: a tree and a surface.
pub const APP_DOCUMENTS: usize = 2;

/// The argv of a pane that runs `spec` with the `phux` binary `program`.
#[must_use]
pub fn helper_argv(program: &str, spec: AppSpec<'_>) -> Vec<String> {
    let mut argv = vec![
        program.to_owned(),
        "agent".into(),
        "app".into(),
        "run".into(),
        spec.name.to_owned(),
    ];
    if let Some(url) = spec.browser {
        argv.push(format!("--browser={url}"));
    }
    if spec.headless {
        argv.push("--headless".into());
    }
    argv
}

/// The argv of a pane that runs `command` (the pane's shell when empty)
/// with a private display, through the `phux` binary `program`
/// (`phux agent display run`).
#[must_use]
pub fn display_argv(program: &str, command: &[String]) -> Vec<String> {
    [program, "agent", "display", "run", "--"]
        .into_iter()
        .map(str::to_owned)
        .chain(command.iter().cloned())
        .collect()
}

/// Why a pane cannot run `spec` usefully, with the remedy.
///
/// On macOS a pane's processes belong to the server's launchd job, which holds no Screen
/// Recording or Accessibility grant, so a non-browser app's window and tree
/// mirrors would fail. `None` for a browser, or off macOS.
#[must_use]
pub fn pane_refusal(spec: &AppSpec<'_>) -> Option<String> {
    (cfg!(target_os = "macos") && spec.browser.is_none()).then(|| {
        format!(
            "a phux pane cannot capture the macOS app {}: its processes hold no Screen Recording or Accessibility grant. Run `phux agent app run {} --pane @N` in a terminal that has both grants",
            spec.name, spec.name
        )
    })
}

/// One document as `phux_documents` lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListedDocument {
    /// Its resource id (`@N`).
    pub id: String,
    /// Its resource kind.
    #[schemars(schema_with = "document_kind")]
    pub kind: &'static str,
    /// The pane it sits under.
    pub parent: Option<String>,
    /// Its name.
    pub name: Option<String>,
    /// `connected`, or `gone` once the process feeding it disconnected.
    #[schemars(schema_with = "producer")]
    pub producer: Option<&'static str>,
    /// What input to it controls: `page`, `window` or `display`.
    #[schemars(schema_with = "control")]
    pub control: Option<&'static str>,
}

impl From<&ResourceInfo> for ListedDocument {
    fn from(info: &ResourceInfo) -> Self {
        Self {
            id: format_terminal_id(&info.id),
            kind: crate::resource::kind_name(info.kind),
            parent: info.parent.as_ref().map(format_terminal_id),
            name: info.title.clone(),
            producer: crate::resource::producer_name(info),
            control: info.control.map(ControlClass::name),
        }
    }
}

fn document_kind(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["accessibility_tree", "pixel_surface", "document"] })
}

fn producer(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"], "enum": ["connected", "gone", null] })
}

fn control(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"], "enum": ["page", "window", "display", null] })
}

/// `phux_documents`: the live document resources.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentListDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// One entry per document.
    pub documents: Vec<ListedDocument>,
    /// Notices for hosts that did not answer, whose documents are missing.
    pub unreachable: &'a [String],
}

/// `phux_app_open`: the app's pane and the documents its helper opened.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AppOpenDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane's terminal id.
    pub terminal_id: u32,
    /// The satellite host the pane runs on; null for a local pane.
    pub satellite: Option<String>,
    /// Whether an earlier spawn with the same key made the pane.
    pub replayed: bool,
    /// The app's pane, `@N`; close it with `phux_app_close`.
    pub pane: String,
    /// The documents the app's helper opened under the pane within the
    /// wait; fewer than two when a producer failed or was slow, so list
    /// again with `phux_documents`.
    pub documents: Vec<ListedDocument>,
}

/// Whether `info` is a document resource: a tree, a surface or a typed document.
#[must_use]
pub const fn is_document(info: &ResourceInfo) -> bool {
    info.kind.is_document()
}

/// The documents under `pane`, once `want` of them exist or `timeout`
/// passes. `None` when the pane is gone: its helper exited.
///
/// # Errors
///
/// A transport error from `GET_STATE`.
pub async fn documents_under(
    socket: &Path,
    pane: &ResourceId,
    want: usize,
    timeout: Duration,
) -> Result<Option<Vec<ListedDocument>>, AttachError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let view = crate::state::get_state(socket).await?;
        let resources = &view.snapshot().resources;
        if !resources.iter().any(|info| info.id == *pane) {
            return Ok(None);
        }
        let documents: Vec<ListedDocument> = resources
            .iter()
            .filter(|info| is_document(info) && info.parent.as_ref() == Some(pane))
            .map(ListedDocument::from)
            .collect();
        if documents.len() >= want || tokio::time::Instant::now() >= deadline {
            return Ok(Some(documents));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_pane_wraps_the_command() {
        assert_eq!(
            display_argv("/bin/phux", &["claude".into(), "-p".into()]),
            ["/bin/phux", "agent", "display", "run", "--", "claude", "-p"]
        );
        assert_eq!(
            display_argv("phux", &[]),
            ["phux", "agent", "display", "run", "--"]
        );
    }

    #[test]
    fn only_a_macos_app_is_refused_a_pane() {
        let app = AppSpec {
            name: "TextEdit",
            browser: None,
            headless: false,
        };
        let refusal = pane_refusal(&app);
        assert_eq!(refusal.is_some(), cfg!(target_os = "macos"));
        if let Some(refusal) = refusal {
            assert!(
                refusal.contains("phux agent app run TextEdit --pane @N"),
                "{refusal}"
            );
        }
        let browser = AppSpec {
            browser: Some("about:blank"),
            ..app
        };
        assert_eq!(pane_refusal(&browser), None);
    }

    #[test]
    fn the_helper_argv_names_the_app_and_its_flags() {
        let app = AppSpec {
            name: "gedit",
            browser: None,
            headless: false,
        };
        assert_eq!(
            helper_argv("phux", app),
            ["phux", "agent", "app", "run", "gedit"]
        );
        let off_screen = AppSpec {
            headless: true,
            ..app
        };
        assert_eq!(
            helper_argv("phux", off_screen),
            ["phux", "agent", "app", "run", "gedit", "--headless"]
        );
        let browser = AppSpec {
            name: "chrome",
            browser: Some("data:text/html,<b>x</b>"),
            headless: true,
        };
        assert_eq!(
            helper_argv("/bin/phux", browser),
            [
                "/bin/phux",
                "agent",
                "app",
                "run",
                "chrome",
                "--browser=data:text/html,<b>x</b>",
                "--headless"
            ]
        );
    }
}
