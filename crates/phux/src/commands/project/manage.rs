//! The list, init, trust, untrust and status verbs of `phux project`.

use std::io;
use std::path::Path;
use std::process::ExitCode;

use super::{
    Project, SCHEMA_VERSION, STATUS_UNKNOWN, catalog, expand_home, fail, load, read_recipe, recipe,
    refuse, refuse_with, resolve, resolve_path, trust,
};
use crate::commands::json_err::codes;
use crate::commands::worktree::live_session_names;

pub(super) fn run_list(json: bool, socket: Option<&Path>) -> ExitCode {
    let entries = match catalog() {
        Ok(entries) => entries,
        Err(err) => return refuse(json, codes::WORKSPACE, &err, "run `phux config check`"),
    };
    let live = live_session_names(socket);
    let rows: Vec<_> = entries
        .iter()
        .map(|entry| {
            let resolved = expand_home(&entry.path)
                .ok()
                .and_then(|path| resolve_path(&path).ok());
            let session = resolved.as_ref().map(Project::session);
            let open = session
                .as_ref()
                .and_then(|session| live.as_ref().map(|names| names.contains(session)));
            (entry, resolved, session, open)
        })
        .collect();
    if json {
        let rows: Vec<_> = rows
            .iter()
            .map(|(entry, resolved, session, open)| {
                serde_json::json!({
                    "name": entry.name,
                    "path": entry.path,
                    "root": resolved.as_ref().map(|project| &project.root),
                    "recipe": entry.recipe,
                    "session": session,
                    "open": open,
                })
            })
            .collect();
        return crate::output::json(&serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "projects": rows,
        }));
    }
    if rows.is_empty() {
        outln!("No projects. Add `[[projects]]` entries to config.toml (see `phux config path`).");
        return ExitCode::SUCCESS;
    }
    for (entry, resolved, _, open) in &rows {
        let state = match (resolved, open) {
            (None, _) => "missing",
            (Some(_), Some(true)) => "open",
            (Some(_), Some(false)) => "-",
            (Some(_), None) => "?",
        };
        outln!("{:<20} {:<8} {}", entry.name, state, entry.path.display());
    }
    ExitCode::SUCCESS
}

pub(super) fn run_init(target: Option<&str>) -> ExitCode {
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => return fail(&err),
    };
    if project.explicit {
        return fail(&format!(
            "project '{}' uses the recipe {} from config.toml; edit that file instead",
            project.name.as_deref().unwrap_or_default(),
            project.recipe.display()
        ));
    }
    if project.recipe.exists() {
        return fail(&format!("{} already exists", project.recipe.display()));
    }
    if let Some(parent) = project.recipe.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return fail(&format!("could not create {}: {err}", parent.display()));
    }
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&project.recipe)
        .and_then(|mut file| io::Write::write_all(&mut file, recipe::STARTER.as_bytes()));
    if let Err(err) = written {
        return fail(&format!(
            "could not write {}: {err}",
            project.recipe.display()
        ));
    }
    // The starter is phux's own text, so approving it trusts nothing new;
    // the first edit makes the file untrusted again.
    let sha256 = trust::digest(recipe::STARTER.as_bytes());
    if let Err(err) = trust::trust(&trust::default_dir(), &project.trust_key(), &sha256) {
        warn!("could not approve the starter recipe: {err}");
    }
    outln!(
        "Wrote {} (approved as written). After editing it, run `phux project trust`; \
         `phux project open` builds the session.",
        project.recipe.display()
    );
    ExitCode::SUCCESS
}

pub(super) fn run_trust(target: Option<&str>) -> ExitCode {
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => return fail(&err),
    };
    if project.explicit {
        outln!(
            "{} comes from config.toml and is already trusted.",
            project.recipe.display()
        );
        return ExitCode::SUCCESS;
    }
    let loaded = match load(&project) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => return fail(&format!("{} does not exist", project.recipe.display())),
        Err(err) => return fail(&err),
    };
    if let Err(err) = trust::trust(&trust::default_dir(), &project.trust_key(), &loaded.sha256) {
        return fail(&err);
    }
    outln!(
        "Trusted {} (sha256 {}).",
        project.recipe.display(),
        loaded.sha256
    );
    ExitCode::SUCCESS
}

pub(super) fn run_untrust(target: Option<&str>) -> ExitCode {
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => return fail(&err),
    };
    if project.explicit {
        return fail(&format!(
            "{} is trusted by config.toml; remove its `recipe` key to revoke it",
            project.recipe.display()
        ));
    }
    match trust::untrust(&trust::default_dir(), &project.trust_key()) {
        Ok(true) => outln!("Revoked approval of {}.", project.recipe.display()),
        Ok(false) => outln!("{} was not approved.", project.recipe.display()),
        Err(err) => return fail(&err),
    }
    ExitCode::SUCCESS
}

/// Exit 0 trusted, 1 untrusted or absent, 2 undeterminable — for `if`.
pub(super) fn run_status(target: Option<&str>, json: bool) -> ExitCode {
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => return status_unknown(json, &err),
    };
    let text = match read_recipe(&project.recipe) {
        Ok(text) => text,
        Err(err) => return status_unknown(json, &err),
    };
    let sha256 = text.as_deref().map(|text| trust::digest(text.as_bytes()));
    let trusted = match (&sha256, project.explicit) {
        (None, _) => false,
        (Some(_), true) => true,
        (Some(sha256), false) => {
            match trust::is_trusted(&trust::default_dir(), &project.trust_key(), sha256) {
                Ok(trusted) => trusted,
                Err(err) => return status_unknown(json, &err),
            }
        }
    };
    if json {
        let _ = crate::output::json(&serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "path": project.root,
            "recipe": project.recipe,
            "present": sha256.is_some(),
            "explicit": project.explicit,
            "trusted": trusted,
            "sha256": sha256,
        }));
    } else {
        let state = match (&sha256, trusted) {
            (None, _) => "absent",
            (Some(_), true) => "trusted",
            (Some(_), false) => "untrusted",
        };
        outln!("{state} {}", project.recipe.display());
    }
    if trusted {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub(super) fn status_unknown(json: bool, err: &str) -> ExitCode {
    refuse_with(
        json,
        codes::WORKSPACE,
        err,
        "check the path and the trust store",
        STATUS_UNKNOWN,
    )
}
