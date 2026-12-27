//! What `phux archive` reads and writes. An archive is a JSON document of
//! sessions, windows, panes, split trees and resumable agent sessions.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;

use crate::commands::ArchiveAction;

pub(crate) mod bridge;
pub(crate) mod model;

use model::{RestoreSummary, parse_archive};

/// `phux archive <action>`.
pub(crate) fn run_archive(action: &ArchiveAction) -> ExitCode {
    let ArchiveAction::Import { archive, json, .. } = action else {
        return ExitCode::FAILURE;
    };
    crate::output::prose_as_json(*json, "archive import --plan", || print_plan(archive))
}

/// Write an archive to the file, else print it.
pub(crate) fn write_out(rendered: &str, output: Option<&Path>) -> ExitCode {
    let Some(path) = output else {
        outln!("{rendered}");
        return ExitCode::SUCCESS;
    };
    // Atomic, so an interrupted save never replaces a good archive with a
    // torn one.
    match phux_server::autosave::write_atomic(path, rendered.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&format!("could not write {}: {err}", path.display())),
    }
}

/// Print the archive's session, host, directory, and project organization.
/// Does not dial a server. The directory is the focused pane's cwd when the
/// session itself has none.
pub(crate) fn print_plan(archive_path: &Path) -> ExitCode {
    let text = match std::fs::read_to_string(archive_path) {
        Ok(text) => text,
        Err(err) => return fail(&format!("could not read {}: {err}", archive_path.display())),
    };
    let archive = match model::parse_archive(&text) {
        Ok(archive) => archive,
        Err(err) => return fail(&err),
    };
    let rows = match model::organization_rows(&archive) {
        Ok(rows) => rows,
        Err(err) => return fail(&err),
    };
    for line in phux_client_core::organization::organization_lines(&rows) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// Print what an import made, and say on stderr what it could not.
pub(crate) fn print_summary(summary: &RestoreSummary) -> ExitCode {
    for failed in &summary.failed {
        error!(
            "archive import: session {} failed: {}",
            crate::output::quoted(&failed.name),
            failed.reason
        );
    }
    let any_failed = !summary.failed.is_empty();
    let print_code = crate::output::json(summary);
    if any_failed {
        ExitCode::FAILURE
    } else {
        print_code
    }
}

/// Read the archive document (a path or `-` for stdin) and parse it.
pub(crate) fn load_archive(archive_path: &Path) -> Result<model::WorkspaceArchive, ExitCode> {
    let input = read_archive_text(archive_path).map_err(|err| fail(&err))?;
    parse_archive(&input).map_err(|err| fail(&err))
}

fn read_archive_text(path: &Path) -> Result<String, String> {
    if path == Path::new("-") {
        let mut input = String::new();
        io::stdin()
            .read_to_string(&mut input)
            .map_err(|err| format!("could not read workspace archive from stdin: {err}"))?;
        return Ok(input);
    }
    fs::read_to_string(path)
        .map_err(|err| format!("could not read workspace archive {}: {err}", path.display()))
}

pub(crate) fn fail(message: &str) -> ExitCode {
    error!("{message}");
    ExitCode::FAILURE
}
