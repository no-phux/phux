//! `phux report` — list, show, and capture local bug-report bundles.
//!
//! The TUI `report-bug` action (`C-a B`) writes a bundle while attached so
//! it can include the live session, pane, and screen. This verb is the
//! agent-facing half: list what is on disk, print one, or capture a
//! logs-only bundle from a shell when the TUI itself is the thing that
//! is broken.

use std::process::ExitCode;

use usage::Subcommands;

mod bundle;

pub(crate) use bundle::keep_client_crash;
use bundle::{
    ReportDraft, WrittenReport, latest_report, list_reports, reports_dir, resolve_report,
    write_bundle,
};

/// `phux report` with no subcommand: inventory. `new` captures; `show`
/// prints one bundle's `report.md`.
pub(crate) fn run(args: crate::commands::ReportArgs) -> ExitCode {
    match args.action {
        None => run_list(args.json.json),
        Some(ReportAction::New { note, stdin, json }) => run_new(&note, stdin, json.json),
        Some(ReportAction::Show { id, json }) => run_show(id, json.json),
    }
}

/// Subcommands of `phux report`.
#[derive(Debug, Subcommands)]
pub(crate) enum ReportAction {
    /// Write a logs-and-version bundle (no live screen)
    ///
    /// Prefer the TUI action (`C-a B`) while attached so the session and pane
    /// are included.
    New {
        /// Optional free-text description of what went wrong.
        note: Vec<String>,
        /// Take the session, pane and screen as JSON from standard input.
        ///
        /// A terminal UI that runs beside phux tells it this way.
        #[usage(long)]
        stdin: bool,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Print one report
    ///
    /// Omit ID to show the latest.
    Show {
        /// Report id (`r-…`), or `latest`.
        id: Option<String>,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
}

fn run_list(json: bool) -> ExitCode {
    let root = reports_dir();
    let reports = list_reports(&root);
    if json {
        return crate::output::json(&json_inventory(&root, &reports));
    }
    if reports.is_empty() {
        out!(
            "phux report: no reports in {}\n\
             Capture one from the TUI with C-a B (report-bug), or run `phux report new`.\n",
            root.display()
        );
        return ExitCode::SUCCESS;
    }
    let latest = latest_report(&root).map(|latest| latest.id);
    let mut table = crate::human::Table::new(&["REPORT", "DIRECTORY"]);
    for report in &reports {
        let id = if latest.as_ref() == Some(&report.id) {
            format!("{} (latest)", report.id)
        } else {
            report.id.clone()
        };
        table.row([id, report.dir.display().to_string()]);
    }
    table.print();
    ExitCode::SUCCESS
}

/// What a terminal UI sees, as it says so on standard input.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct LiveView {
    session: Option<String>,
    pane: Option<String>,
    window: Option<usize>,
    viewport: Option<(u16, u16)>,
    alt_screen: Option<bool>,
    mouse_tracking: Option<bool>,
    screen: Option<String>,
}

impl LiveView {
    /// More than any pane keeps.
    const MOST: u64 = 64 << 20;

    fn read(from: impl std::io::Read) -> serde_json::Result<Self> {
        serde_json::from_reader(std::io::BufReader::new(from.take(Self::MOST)))
    }
}

fn run_new(note: &[String], stdin: bool, json: bool) -> ExitCode {
    let note = {
        let joined = note.join(" ");
        let trimmed = joined.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let view = if stdin {
        LiveView::read(std::io::stdin().lock())
    } else {
        Ok(LiveView::default())
    };
    let view = match view {
        Ok(view) => view,
        Err(err) => {
            return crate::commands::json_err::Refusal::new(
                crate::commands::json_err::codes::IO,
                format!("could not read the view on standard input: {err}"),
                "pass one JSON object, or leave out --stdin",
                2,
            )
            .emit(json);
        }
    };
    let draft = ReportDraft {
        note,
        session: view.session.filter(|name| !name.trim().is_empty()),
        pane: view.pane,
        window: view.window,
        viewport: view.viewport,
        alt_screen: view.alt_screen,
        mouse_tracking: view.mouse_tracking,
        screen: view.screen,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    match write_bundle(&draft) {
        Ok(written) => {
            if json {
                return crate::output::json(&json_one(&written));
            }
            outln!("{}", written.dir.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            if json {
                return crate::commands::json_err::Refusal::new(
                    crate::commands::json_err::codes::IO,
                    format!("could not write a bug report: {err}"),
                    "check that the phux state directory is writable; `phux doctor` names it",
                    1,
                )
                .emit(true);
            }
            error!("report: could not write a bug report: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_show(id: Option<String>, json: bool) -> ExitCode {
    let root = reports_dir();
    let Some(report) = resolve_report(&root, id.as_deref()) else {
        let message = id.map_or_else(
            || format!("no reports in {}", root.display()),
            |id| format!("no report named {id} in {}", root.display()),
        );
        if json {
            return crate::commands::json_err::Refusal::new(
                crate::commands::json_err::codes::NO_SUCH_TARGET,
                message,
                "capture one from the TUI with C-a B, or run `phux report new`",
                1,
            )
            .emit(true);
        }
        error!("report: {message}");
        return ExitCode::FAILURE;
    };
    if json {
        return crate::output::json(&json_one(&report));
    }
    let markdown = report.dir.join("report.md");
    match std::fs::read_to_string(&markdown) {
        Ok(body) => {
            out!("{}", body);
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("report: could not read {}: {err}", markdown.display());
            ExitCode::FAILURE
        }
    }
}

fn json_inventory(root: &std::path::Path, reports: &[WrittenReport]) -> serde_json::Value {
    let latest = latest_report(root);
    serde_json::json!({
        "schema_version": 1,
        "reports_dir": root.display().to_string(),
        "latest": latest.as_ref().map(|r| r.id.clone()),
        "reports": reports.iter().map(json_one).collect::<Vec<_>>(),
    })
}

fn json_one(report: &WrittenReport) -> serde_json::Value {
    serde_json::json!({
        "id": report.id,
        "path": report.dir.display().to_string(),
        "report": report.dir.join("report.md").display().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::LiveView;

    #[test]
    fn a_view_is_read_from_one_json_object() -> serde_json::Result<()> {
        let all = r#"{"session":"work","window":1,"viewport":[80,24],"pane":"@7",
            "alt_screen":false,"mouse_tracking":true,"screen":"$ ls\n","later":1}"#;
        let view = LiveView::read(all.as_bytes())?;
        assert_eq!(view.session.as_deref(), Some("work"));
        assert_eq!((view.window, view.viewport), (Some(1), Some((80, 24))));
        assert_eq!(view.pane.as_deref(), Some("@7"));
        assert_eq!(
            (view.alt_screen, view.mouse_tracking),
            (Some(false), Some(true))
        );
        assert_eq!(view.screen.as_deref(), Some("$ ls\n"));
        let bare = LiveView::read(&b"{}"[..])?;
        assert!(bare.pane.is_none() && bare.screen.is_none());
        for bad in ["", "[1]", "{\"window\":-1}"] {
            assert!(LiveView::read(bad.as_bytes()).is_err(), "{bad}");
        }
        Ok(())
    }
}
