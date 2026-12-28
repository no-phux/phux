//! `phux project` — named checkouts and trusted session recipes.
//!
//! A layer like `phux worktree`: it resolves a checkout, names its session with
//! the same pure function, and makes that session from the checkout's
//! `.phux/project.toml`. The server learns nothing about projects. A repository
//! recipe runs only after its exact bytes are approved on this machine;
//! reopening a live session never reruns it.

use std::io::{self, IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::socket::default_socket_path;

use crate::commands::ProjectAction;
use crate::commands::json_err::{self, codes};
use crate::commands::verbs::project::{Checkout, link, open};
use crate::commands::worktree::session_name_for;

mod manage;
use manage::{run_init, run_list, run_status, run_trust, run_untrust};
pub(crate) mod recipe;
mod trust;

/// Where a checkout keeps its recipe.
const RECIPE_PATH: &str = ".phux/project.toml";
const SCHEMA_VERSION: u8 = 1;

/// Exit code of `project status` when trust cannot be determined.
const STATUS_UNKNOWN: u8 = 2;

pub(crate) fn run_project(action: &ProjectAction, socket: Option<&Path>) -> ExitCode {
    let there = || socket.map_or_else(default_socket_path, Path::to_path_buf);
    match action {
        ProjectAction::Open { target, json } => run_open(target.as_deref(), *json, &there()),
        ProjectAction::List { json } => run_list(*json, socket),
        ProjectAction::Init { target, json } => {
            crate::output::prose_as_json(*json, "project init", || run_init(target.as_deref()))
        }
        ProjectAction::Trust { target, json } => {
            crate::output::prose_as_json(*json, "project trust", || run_trust(target.as_deref()))
        }
        ProjectAction::Untrust { target, json } => {
            crate::output::prose_as_json(*json, "project untrust", || {
                run_untrust(target.as_deref())
            })
        }
        ProjectAction::Status { target, json } => run_status(target.as_deref(), *json),
        ProjectAction::Link { session, name, .. } => link(&there(), session, Some(name)),
        ProjectAction::Unlink { session, .. } => link(&there(), session, None),
    }
}

/// A resolved checkout and the recipe that belongs to it.
#[derive(Debug)]
struct Project {
    /// The catalog name, when `TARGET` named one.
    name: Option<String>,
    /// The checkout root: the git work tree, or the directory itself.
    root: PathBuf,
    /// The repository identity approvals are keyed on.
    identity: PathBuf,
    /// The recipe file (which may not exist).
    recipe: PathBuf,
    /// The recipe came from `config.toml`, so it needs no approval.
    explicit: bool,
}

impl Project {
    fn session(&self) -> String {
        session_name_for(&self.root)
    }

    fn label(&self) -> String {
        // Catalog names are CLI aliases. The project grouping is stable
        // whether a checkout or any of its worktrees is opened by name/path.
        let repository = if self.identity.file_name().is_some_and(|name| name == ".git") {
            self.identity.parent().unwrap_or(&self.root)
        } else {
            &self.identity
        };
        repository
            .file_name()
            .unwrap_or(self.root.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    fn trust_key(&self) -> trust::TrustKey {
        let recipe = self
            .recipe
            .strip_prefix(&self.root)
            .map_or_else(|_| self.recipe.clone(), Path::to_path_buf);
        trust::TrustKey {
            identity: self.identity.clone(),
            recipe,
        }
    }
}

/// Resolve `TARGET`: a `[[projects]]` name first, else a path (default `.`).
fn resolve(target: Option<&str>) -> Result<Project, String> {
    if let Some(name) = target
        && let Some(entry) = catalog()?.into_iter().find(|entry| entry.name == name)
    {
        let path = expand_home(&entry.path)?;
        let mut project = resolve_path(&path)?;
        project.name = Some(entry.name);
        if let Some(recipe) = entry.recipe {
            project.recipe = expand_home(&recipe)?;
            project.explicit = true;
        }
        return Ok(project);
    }
    resolve_path(Path::new(target.unwrap_or(".")))
}

fn resolve_path(path: &Path) -> Result<Project, String> {
    let dir = path
        .canonicalize()
        .map_err(|err| format!("{}: {err}", path.display()))?;
    if !dir.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    let (root, identity) = match git_root(&dir) {
        Some((root, common)) => (root, common),
        None => (dir.clone(), dir),
    };
    let recipe = root.join(RECIPE_PATH);
    Ok(Project {
        name: None,
        root,
        identity,
        recipe,
        explicit: false,
    })
}

/// `(work tree root, canonical common dir)` for a directory inside git; the
/// common dir is what every worktree of one repository shares.
fn git_root(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    use crate::commands::git::git_text;
    let root = PathBuf::from(
        git_text(dir, &["rev-parse", "--show-toplevel"])
            .ok()?
            .trim(),
    )
    .canonicalize()
    .ok()?;
    let common = git_text(&root, &["rev-parse", "--git-common-dir"]).ok()?;
    let common = root.join(common.trim()).canonicalize().ok()?;
    Some((root, common))
}

fn catalog() -> Result<Vec<phux_config::ProjectConfigEntry>, String> {
    let config =
        phux_config::loader::load().map_err(|err| format!("could not read config: {err}"))?;
    phux_config::toml_registry::reject_duplicate_names(
        config.projects.iter().map(|entry| entry.name.as_str()),
        "project",
    )?;
    Ok(config.projects)
}

/// `~/x` against `$HOME`; anything else must already be absolute.
fn expand_home(path: &Path) -> Result<PathBuf, String> {
    if let Ok(rest) = path.strip_prefix("~") {
        let home = std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .ok_or_else(|| format!("{}: HOME is not set", path.display()))?;
        return Ok(PathBuf::from(home).join(rest));
    }
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Err(format!(
        "{}: catalog paths must be absolute or start with `~/`",
        path.display()
    ))
}

/// The recipe's bytes, `None` when the file does not exist.
fn read_recipe(path: &Path) -> Result<Option<String>, String> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if meta.len() > recipe::MAX_RECIPE_BYTES {
        return Err(format!(
            "{} is larger than {} bytes",
            path.display(),
            recipe::MAX_RECIPE_BYTES
        ));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|mut file| file.read_to_string(&mut text))
        .map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(Some(text))
}

/// A validated recipe ready to compile, with its digest.
struct Loaded {
    text: String,
    sha256: String,
    tabs: Vec<recipe::TabPlan>,
}

/// Read and fully validate the project's recipe, `None` when there is none.
fn load(project: &Project) -> Result<Option<Loaded>, String> {
    let Some(text) = read_recipe(&project.recipe)? else {
        if project.explicit {
            return Err(format!(
                "recipe {} from config.toml does not exist",
                project.recipe.display()
            ));
        }
        return Ok(None);
    };
    let parsed =
        recipe::parse(&text).map_err(|err| format!("{}: {err}", project.recipe.display()))?;
    // Every check runs before trust is asked or recorded.
    let tabs = recipe::compile(Some(&parsed), &project.root)
        .map_err(|err| format!("{}: {err}", project.recipe.display()))?;
    Ok(Some(Loaded {
        sha256: trust::digest(text.as_bytes()),
        text,
        tabs,
    }))
}

fn run_open(target: Option<&str>, json: bool, socket: &Path) -> ExitCode {
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => {
            let remedy = "pass a directory or a `[[projects]]` name";
            return refuse(json, codes::WORKSPACE, &err, remedy);
        }
    };
    let want = Checkout {
        project: project.name.as_deref(),
        label: project.label(),
        root: &project.root,
        session: project.session(),
    };
    open(socket, want, || tabs(&project, json))
}

/// What the recipe asks for, once it may run. A session that is there is
/// reopened without reading it.
fn tabs(project: &Project, json: bool) -> Result<Vec<recipe::TabPlan>, ExitCode> {
    let broken = |err: String| {
        let remedy = "fix the recipe, then open the project again";
        refuse(json, codes::WORKSPACE, &err, remedy)
    };
    let Some(loaded) = load(project).map_err(broken)? else {
        return recipe::compile(None, &project.root).map_err(broken);
    };
    approve_for_open(project, &loaded, json)?;
    Ok(loaded.tabs)
}

/// The recipe as a person reads it before the yes. What a terminal would obey
/// or turn around stands there as `\u{9b}`, so no comment can hide a command.
fn for_review(text: &str) -> String {
    let text = phux_protocol::text::plain_message(text);
    let mut shown = String::new();
    for line in text.lines() {
        shown.push_str("    ");
        shown.push_str(line);
        shown.push('\n');
    }
    shown
}

/// Admit `loaded` for this open: config-owned, already approved, or approved
/// now at the terminal after the user reads it.
fn approve_for_open(project: &Project, loaded: &Loaded, json: bool) -> Result<(), ExitCode> {
    if project.explicit {
        return Ok(());
    }
    let key = project.trust_key();
    let dir = trust::default_dir();
    match trust::is_trusted(&dir, &key, &loaded.sha256) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(err) => {
            return Err(refuse(
                json,
                codes::WORKSPACE,
                &err,
                "repair or remove the trust store",
            ));
        }
    }
    let remedy = format!(
        "read {} and run `phux project trust {}` to approve it",
        project.recipe.display(),
        project.root.display()
    );
    if json || !io::stdin().is_terminal() {
        return Err(refuse_with(
            json,
            codes::WORKSPACE,
            &format!("project recipe {} is not trusted", project.recipe.display()),
            &remedy,
            super::confirm::NOT_CONFIRMED,
        ));
    }
    let what = if trust::is_known(&dir, &key).unwrap_or_default() {
        "has changed since it was approved"
    } else {
        "has not been approved on this machine"
    };
    warn!(
        "{} can run commands and {what}:\n",
        project.recipe.display()
    );
    eprintln!("{}", for_review(&loaded.text));
    super::confirm::consent_for(false, false, true, "trust and run this recipe", || {
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .ok()
            .filter(|read| *read > 0)
            .map(|_| line)
    })?;
    trust::trust(&dir, &key, &loaded.sha256).map_err(|err| {
        refuse(
            false,
            codes::WORKSPACE,
            &err,
            "repair or remove the trust store",
        )
    })
}

fn refuse(json: bool, code: &'static str, message: &str, remedy: &str) -> ExitCode {
    refuse_with(json, code, message, remedy, 1)
}

/// One failure, as the shared `--json` error document or a prose line.
fn refuse_with(json: bool, code: &'static str, message: &str, remedy: &str, exit: u8) -> ExitCode {
    if json {
        return json_err::Refusal::new(code, message.to_owned(), remedy, exit).emit(true);
    }
    error!("{message}");
    hint!("{remedy}");
    ExitCode::from(exit)
}

fn fail(message: &str) -> ExitCode {
    error!("{message}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests;
