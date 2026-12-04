//! `phux project` — named checkouts and trusted session recipes.
//!
//! A composition layer like `phux worktree`: it resolves a
//! checkout, names its session with the same pure function, compiles the
//! checkout's `.phux/project.toml` into a session archive, and builds it
//! with `phux archive`'s engine: an import, then a relaunch of its panes. The server learns nothing about
//! projects. A repository recipe runs only after its exact bytes are
//! approved on this machine; reopening a live session never reruns it.

use std::io::{self, IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_config::socket::default_socket_path;

use crate::commands::archive::{ImportKind, RestoreError, import_archive, relaunch_imported};
use crate::commands::json_err::{self, codes};
use crate::commands::worktree::{live_session_names, session_name_for};
use crate::commands::{ProjectAction, cli_runtime};

pub(crate) mod inspect;
mod manage;
use manage::{run_init, run_list, run_status, run_trust, run_untrust};
mod recipe;
mod trust;

/// Where a checkout keeps its recipe.
const RECIPE_PATH: &str = ".phux/project.toml";
const SCHEMA_VERSION: u8 = 1;

/// Exit code of `project status` when trust cannot be determined.
const STATUS_UNKNOWN: u8 = 2;

pub(crate) fn run_project(action: &ProjectAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        ProjectAction::Open {
            target,
            json,
            prefer_native,
        } => run_open(target.as_deref(), *json, *prefer_native, socket),
        ProjectAction::List { json } => run_list(*json, socket.as_deref()),
        ProjectAction::Init { target } => run_init(target.as_deref()),
        ProjectAction::Trust { target } => run_trust(target.as_deref()),
        ProjectAction::Untrust { target } => run_untrust(target.as_deref()),
        ProjectAction::Status { target, json } => run_status(target.as_deref(), *json),
        ProjectAction::Inspect { path, json } => inspect::run_inspect(path, *json),
        ProjectAction::Link {
            session,
            name,
            json,
            remote,
        } => crate::commands::org::run_set_project(
            session,
            Some(name),
            *json,
            crate::commands::server_target::ServerSpec {
                socket,
                remote: remote.remote.clone(),
            },
        ),
        ProjectAction::Unlink {
            session,
            json,
            remote,
        } => crate::commands::org::run_set_project(
            session,
            None,
            *json,
            crate::commands::server_target::ServerSpec {
                socket,
                remote: remote.remote.clone(),
            },
        ),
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
    recipe: recipe::Recipe,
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
    // Compile once now so every check runs before trust is asked or recorded.
    recipe::compile(
        Some(&parsed),
        &project.root,
        &project.session(),
        &project.label(),
        recipe::LaunchPreference::Validate,
    )
    .map_err(|err| format!("{}: {err}", project.recipe.display()))?;
    Ok(Some(Loaded {
        sha256: trust::digest(text.as_bytes()),
        text,
        recipe: parsed,
    }))
}

// ---------------------------------------------------------------------------
// open
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenDisposition {
    Created,
    Existing,
    /// A concurrent creator owns the record and must finish launching its
    /// panes; never seed a replacement shell while it is still building.
    Joining,
}

/// Serialize opens by server socket and derived session name, including
/// empty-session shell seeding. The lock lives beside the socket, so even
/// clients with different config/state directories share it. Never unlink
/// the inode while another process may still hold it.
fn open_lock(socket: &Path, session: &str) -> Result<std::fs::File, String> {
    let parent = socket
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    let dir = parent
        .canonicalize()
        .map_err(|err| format!("could not resolve {}: {err}", parent.display()))?;
    let socket_name = socket
        .file_name()
        .ok_or_else(|| format!("{} has no socket filename", socket.display()))?;
    let identity = format!("{}\0{session}", socket_name.to_string_lossy());
    let path = dir.join(format!(
        ".phux-project-open-{}.lock",
        trust::digest(identity.as_bytes())
    ));
    let file = rustix::fs::open(
        &path,
        rustix::fs::OFlags::CREATE
            | rustix::fs::OFlags::RDWR
            | rustix::fs::OFlags::CLOEXEC
            | rustix::fs::OFlags::NOFOLLOW,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )
    .map(std::fs::File::from)
    .map_err(|err| format!("could not open {}: {err}", path.display()))?;
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::WOULDBLOCK) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => return Err(format!("could not lock {}: {err}", path.display())),
        }
    }
}

fn run_open(
    target: Option<&str>,
    json: bool,
    prefer_native: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    if !json && let Err(code) = super::attach::interactive_tty_preflight() {
        return code;
    }
    let project = match resolve(target) {
        Ok(project) => project,
        Err(err) => {
            return refuse(
                json,
                codes::WORKSPACE,
                &err,
                "pass a directory or a `[[projects]]` name",
            );
        }
    };
    let session = project.session();
    let socket_path = socket.clone().unwrap_or_else(default_socket_path);
    if let Err(code) = super::ensure_socket_path_fits(&socket_path) {
        return code;
    }
    if !json && let Err(code) = super::attach::nested_attach_guard(&socket_path) {
        return code;
    }

    let lock = match open_lock(&socket_path, &session) {
        Ok(lock) => lock,
        Err(err) => return refuse(json, codes::WORKSPACE, &err, "retry project open"),
    };
    // A live session is reopened without rereading its recipe. Creation
    // checks for a name collision again before relaunching any panes.
    let live = live_session_names(Some(&socket_path)).is_some_and(|names| names.contains(&session));
    let disposition = if live {
        OpenDisposition::Existing
    } else {
        match create(&project, &session, &socket_path, json, prefer_native) {
            Ok(disposition) => disposition,
            Err(code) => return code,
        }
    };
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let terminal_id = match rt.block_on(async {
        if disposition == OpenDisposition::Joining {
            for _ in 0..100 {
                if let Some(id) = phux_client::session::check_session_directory(
                    &socket_path,
                    &session,
                    &project.root,
                    false,
                )
                .await?
                {
                    return Ok(Some(id));
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            return Err(format!(
                "session {session} is still being built by another opener; retry",
                session = crate::output::quoted(&session)
            ));
        }
        phux_client::session::check_session_directory(&socket_path, &session, &project.root, true)
            .await
    }) {
        Ok(Some(id)) => id,
        Ok(None) => {
            return refuse(
                json,
                codes::NO_SUCH_TARGET,
                &format!(
                    "session {} has no local pane to address",
                    crate::output::quoted(session)
                ),
                "run `phux ls --json` to inspect the session",
            );
        }
        Err(err) => {
            return refuse(
                json,
                codes::WORKSPACE,
                &err,
                "choose another session name or remove the conflicting session",
            );
        }
    };
    drop(lock);
    if !json {
        return super::attach::run_attach(Some(session), socket);
    }
    crate::output::json(&serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "project": project.name,
        "path": project.root,
        "session": session,
        "created": disposition == OpenDisposition::Created,
        "terminal_id": terminal_id,
    }))
}

/// Build the session from the recipe (asking for trust when needed).
fn create(
    project: &Project,
    session: &str,
    socket_path: &Path,
    json: bool,
    prefer_native: bool,
) -> Result<OpenDisposition, ExitCode> {
    let loaded = load(project).map_err(|err| {
        refuse(
            json,
            codes::WORKSPACE,
            &err,
            "fix the recipe, then open the project again",
        )
    })?;
    if let Some(loaded) = &loaded {
        approve_for_open(project, loaded, json)?;
    }
    let archive = recipe::compile(
        loaded.as_ref().map(|loaded| &loaded.recipe),
        &project.root,
        session,
        &project.label(),
        if prefer_native {
            recipe::LaunchPreference::Native
        } else {
            recipe::LaunchPreference::Terminal
        },
    )
    .map_err(|err| {
        refuse(
            json,
            codes::WORKSPACE,
            &err,
            "fix the recipe, then open the project again",
        )
    })?;

    if let Err(err) = super::server::ensure_server_unseeded(socket_path, json) {
        tracing::debug!(error = %err, "auto-spawn failed on the project open path");
    }
    let rt = cli_runtime()?;
    // ADR-0168: the session carries the checkout's project identity, named
    // by the `[[projects]]` label when there is one.
    let attrs = phux_client::project_identity::creation_attrs(
        &project.root,
        &super::ls::local_hostname(),
        project.name.as_deref(),
    );
    // R16: import the recipe's session without starting anything, then start
    // its panes, as two explicit steps.
    let built = rt.block_on(async {
        let imported = import_archive(
            socket_path,
            &archive,
            "project open",
            ImportKind::Project {
                directory: &project.root,
            },
            &attrs,
        )
        .await?;
        // A colliding session can appear between the first lookup and import.
        // Check before relaunching any panes or attaching to it.
        phux_client::session::check_session_directory(socket_path, session, &project.root, false)
            .await
            .map_err(RestoreError::Failed)?;
        if imported.skipped_existing(session) || imported.name_taken(session) {
            return Ok::<_, RestoreError>(None);
        }
        Ok(Some(relaunch_imported(socket_path, imported).await))
    });
    let summary = match built {
        Ok(Some(summary)) => summary,
        Ok(None) => return Ok(OpenDisposition::Joining),
        Err(RestoreError::Reported(code)) => return Err(code),
        Err(RestoreError::Failed(err)) => {
            return Err(refuse(
                json,
                codes::WORKSPACE,
                &err,
                "fix the recipe, then open the project again",
            ));
        }
    };
    for warning in &summary.warnings {
        warn!("{}", warning.message);
    }
    if let Some(failed) = summary.failed.first() {
        return Err(refuse(
            json,
            codes::WORKSPACE,
            &format!(
                "could not build session '{}': {}",
                failed.name, failed.reason
            ),
            "every pane it started was closed again; fix the cause and retry",
        ));
    }
    Ok(OpenDisposition::Created)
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
    warn!(
        "{} can run commands and has not been approved on this machine:\n",
        project.recipe.display()
    );
    // Trust review prints the recipe verbatim; rewriting it would hide what runs.
    for line in loaded.text.lines() {
        eprintln!("    {line}");
    }
    eprintln!();
    super::confirm::consent(false, true, "trust and run this recipe", || {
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
