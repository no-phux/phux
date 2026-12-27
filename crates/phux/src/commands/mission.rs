//! `phux mission`: tasks in the local work store.
//!
//! `list`, `show`, `edit`, `archive`, `restore`, and `keeper` call the
//! store's keeper. The keeper watches the phux server and projects each
//! bound agent's state into the task. `start` and `add --start` also dial
//! the phux server to create the worktree session.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::Runs;
use phux_work::mission::{
    ListDocument, MutationDocument, SCHEMA, SCHEMA_VERSION, ShowDocument, Verb,
};
use phux_work::{
    AddObjective, Alias, Client, EditObjective, Endpoint, KeeperExit, Launcher, ListFilter,
    OperationId, RevisionEdit,
};

use super::json_err::codes;

/// A keeper with no request for this long exits; the next verb starts another.
const KEEPER_IDLE_EXIT: Duration = Duration::from_secs(600);
/// Overrides [`KEEPER_IDLE_EXIT`] for a keeper started without `--idle-exit`.
const KEEPER_IDLE_ENV: &str = "PHUX_WORK_IDLE_EXIT_SECS";

#[derive(Debug, usage::Subcommands)]
pub(crate) enum MissionAction {
    /// Add a task and print its alias
    Add {
        /// Task title.
        #[usage(value_name = "TITLE")]
        title: String,
        /// Description stored with the task.
        #[usage(long)]
        description: Option<String>,
        /// Repo id the alias is allocated under, such as `phux` for `phux/3`.
        /// Defaults to the origin remote, or the current directory's name when
        /// there is no remote.
        #[usage(long, value_name = "ID")]
        repo: Option<String>,
        /// Start the new task in its own worktree session.
        #[usage(long)]
        start: bool,
        /// Agent for `--start`, as KIND or KIND/MODEL.
        #[usage(long, value_name = "KIND[/MODEL]")]
        agent: Option<String>,
        #[usage(flatten)]
        op: OpOpt,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Start a task in its own worktree session with an agent
    Start {
        /// Task alias in `repo/n` form, such as `phux/3`.
        #[usage(value_name = "ALIAS")]
        alias: String,
        /// Agent as KIND or KIND/MODEL. Defaults to `[mission] agent`.
        #[usage(long, value_name = "KIND[/MODEL]")]
        agent: Option<String>,
        #[usage(flatten)]
        rev: RevOpt,
        #[usage(flatten)]
        op: OpOpt,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// List tasks
    List {
        /// Only tasks for this repo id.
        #[usage(long, value_name = "ID")]
        repo: Option<String>,
        /// List archived tasks instead of active ones.
        #[usage(long)]
        archived: bool,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Show one task
    Show {
        /// Task alias in `repo/n` form, such as `phux/3`.
        #[usage(value_name = "ALIAS")]
        alias: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Change a task's title or description
    Edit {
        /// Task alias in `repo/n` form, such as `phux/3`.
        #[usage(value_name = "ALIAS")]
        alias: String,
        /// New title.
        #[usage(long)]
        title: Option<String>,
        /// New description.
        #[usage(long)]
        description: Option<String>,
        #[usage(flatten)]
        rev: RevOpt,
        #[usage(flatten)]
        op: OpOpt,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Archive a task
    #[usage(after_help = "See also: `phux archive` exports sessions to a file.")]
    Archive {
        /// Task alias in `repo/n` form, such as `phux/3`.
        #[usage(value_name = "ALIAS")]
        alias: String,
        #[usage(flatten)]
        rev: RevOpt,
        #[usage(flatten)]
        op: OpOpt,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Restore an archived task
    #[usage(
        after_help = "See also: `phux restore` and `phux relaunch` start panes again; this brings back a task."
    )]
    Restore {
        /// Task alias in `repo/n` form, such as `phux/3`.
        #[usage(value_name = "ALIAS")]
        alias: String,
        #[usage(flatten)]
        rev: RevOpt,
        #[usage(flatten)]
        op: OpOpt,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Run the background process that writes the work store
    ///
    /// The one process that opens this state directory's work store. The
    /// other verbs start it on demand, so it rarely needs running by hand.
    /// While a task is working or queued, it stays up and writes that
    /// task's agent state into the task. It exits after `--idle-exit`
    /// seconds without a request only when nothing is working or queued.
    Keeper {
        /// How long without a request before exiting, when no task is
        /// working or queued. Default 10m. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        idle_exit: Option<crate::commands::duration::DurationArg>,
        /// phux server socket to project from. Defaults to `PHUX_SOCKET`,
        /// then this profile's socket.
        #[usage(long, value_name = "PATH")]
        server_socket: Option<std::path::PathBuf>,
    },
}

#[derive(Debug, usage::Args)]
pub(crate) struct OpOpt {
    /// Repeat a write safely: 32 hex digits. The same id returns the first result.
    #[usage(long, value_name = "HEX32")]
    operation_id: Option<String>,
}

#[derive(Debug, usage::Args)]
pub(crate) struct RevOpt {
    /// Required. The task's current revision; the write is refused when it differs.
    #[usage(long, value_name = "N")]
    expected_revision: Option<u64>,
}

/// Run `phux mission` as parsed: bare `phux mission` prints its help.
pub(crate) fn run(
    args: crate::commands::MissionArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    args.action.map_or_else(print_help, |action| {
        run_action(action, socket).unwrap_or_else(|code| code)
    })
}

fn print_help() -> ExitCode {
    let spec = crate::Cli::spec();
    let Some(mission) = spec
        .root
        .subcommands
        .iter()
        .find(|sub| sub.cmd.name == "mission")
    else {
        return ExitCode::from(2);
    };
    let Some(page) = crate::render_help_page(mission.cmd, true, usage::help::Style::PLAIN) else {
        return ExitCode::from(2);
    };
    outln!("{page}");
    ExitCode::SUCCESS
}

fn run_action(
    action: MissionAction,
    socket: Option<std::path::PathBuf>,
) -> Result<ExitCode, ExitCode> {
    if let MissionAction::Keeper {
        idle_exit,
        server_socket,
    } = action
    {
        return Ok(keeper(
            idle_exit.map(super::duration::DurationArg::secs_ceil),
            server_socket.or(socket),
        ));
    }
    let json = wants_json(&action);
    let is_start = matches!(
        action,
        MissionAction::Add { start: true, .. } | MissionAction::Start { .. }
    );
    let server = socket
        .clone()
        .unwrap_or_else(phux_config::socket::default_socket_path);
    if is_start && !Runs::at(&server).is_other() {
        // Before the task is added, so that nothing is left half done.
        return Err(report_code(
            json,
            codes::UNSUPPORTED_SERVER,
            "a phux 2.0 server starts no worker for a mission yet; nothing was changed",
            "add the task without `--start`; `phux worktree new --help` says how to start an agent \
             on a branch of its own",
            1,
        ));
    }
    let store = client_watching(json, socket.clone())?;
    match action {
        MissionAction::Add {
            title,
            description,
            repo,
            start,
            agent,
            op,
            ..
        } => add(
            &store,
            json,
            &title,
            description.as_deref(),
            repo.as_deref(),
            start,
            agent.as_deref(),
            &op,
            socket,
        ),
        MissionAction::Start {
            alias,
            agent,
            rev,
            op,
            ..
        } => {
            let alias = parse_alias(json, &alias)?;
            let expected = require_expected(&store, json, &alias, rev.expected_revision)?;
            Ok(super::mission_start::start_existing(
                &store,
                json,
                &alias,
                agent.as_deref(),
                expected,
                &op,
                socket,
            ))
        }
        MissionAction::List { repo, archived, .. } => {
            Ok(list(&store, json, repo.as_deref(), archived))
        }
        MissionAction::Show { alias, .. } => show(&store, json, &alias),
        MissionAction::Edit {
            alias,
            title,
            description,
            rev,
            op,
            ..
        } => edit(
            &store,
            json,
            &alias,
            title.as_deref(),
            description.as_deref(),
            &rev,
            &op,
        ),
        MissionAction::Archive { alias, rev, op, .. } => {
            set_archived(&store, json, &alias, &rev, &op, true)
        }
        MissionAction::Restore { alias, rev, op, .. } => {
            set_archived(&store, json, &alias, &rev, &op, false)
        }
        MissionAction::Keeper { .. } => unreachable!("handled above"),
    }
}

const fn wants_json(action: &MissionAction) -> bool {
    match action {
        MissionAction::Add { json, .. }
        | MissionAction::Start { json, .. }
        | MissionAction::List { json, .. }
        | MissionAction::Show { json, .. }
        | MissionAction::Edit { json, .. }
        | MissionAction::Archive { json, .. }
        | MissionAction::Restore { json, .. } => json.json,
        MissionAction::Keeper { .. } => false,
    }
}

pub(crate) fn endpoint() -> Endpoint {
    Endpoint::new(
        &phux_config::instance::state_dir(),
        &phux_config::instance::runtime_dir(),
    )
}

pub(crate) fn client(json: bool) -> Result<Client, ExitCode> {
    client_watching(json, None)
}

pub(crate) fn client_watching(
    json: bool,
    socket: Option<std::path::PathBuf>,
) -> Result<Client, ExitCode> {
    let endpoint = endpoint();
    let program = phux_config::instance::running_executable().map_err(|err| {
        fail(
            json,
            &phux_work::Error::Keeper(format!("could not find this phux binary: {err}")),
        )
    })?;
    let log = endpoint.store.parent().map(|dir| dir.join("keeper.log"));
    let mut args = vec!["mission".into(), "keeper".into()];
    if let Some(socket) = socket {
        args.push("--server-socket".into());
        args.push(socket.into());
    }
    let launcher = Launcher { program, args, log };
    Ok(Client::new(endpoint, Some(launcher)))
}

fn keeper(idle_exit: Option<u64>, server_socket: Option<std::path::PathBuf>) -> ExitCode {
    let idle = idle_exit
        .or_else(|| std::env::var(KEEPER_IDLE_ENV).ok()?.parse().ok())
        .map_or(KEEPER_IDLE_EXIT, Duration::from_secs);
    let socket = server_socket.unwrap_or_else(super::mission_project::default_server_socket);
    let watched = socket.clone();
    // A server that is gone for good (a stopped daemon, a test's temp
    // socket) no longer holds the keeper up for its open work; the next
    // verb starts another keeper.
    let server_alive = move || std::os::unix::net::UnixStream::connect(&watched).is_ok();
    match phux_work::run_keeper_with(
        &endpoint(),
        idle,
        move || {
            // No task follows a program on a 2.0 server yet.
            if Runs::at(&socket).is_other() {
                super::mission_project::spawn(socket);
            }
        },
        server_alive,
    ) {
        Ok(KeeperExit::StoreFailed) => ExitCode::from(1),
        Ok(KeeperExit::Idle | KeeperExit::AlreadyRunning | KeeperExit::Stale) => ExitCode::SUCCESS,
        Err(err) => {
            error!("{err}");
            ExitCode::from(1)
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one argument per `mission add` input, including the optional start"
)]
fn add(
    store: &Client,
    json: bool,
    title: &str,
    description: Option<&str>,
    repo: Option<&str>,
    start: bool,
    agent: Option<&str>,
    op: &OpOpt,
    socket: Option<std::path::PathBuf>,
) -> Result<ExitCode, ExitCode> {
    if agent.is_some() && !start {
        return Ok(usage(
            json,
            "--agent requires --start",
            "pass --start, or drop --agent",
        ));
    }
    let repo = repo.map_or_else(|| default_repo(json), |repo| Ok(repo.to_owned()))?;
    let operation_id = operation_id(json, op)?;
    Ok(
        match store.add(AddObjective {
            repo,
            title: title.to_owned(),
            description: description.unwrap_or("").to_owned(),
            operation_id,
            actor: actor(),
        }) {
            Ok(applied) if start => super::mission_start::start_new(
                store,
                json,
                &applied.objective,
                agent,
                super::mission_start::start_operation(applied.operation_id),
                socket,
            ),
            Ok(applied) => emit_mutation(json, Verb::Add, &applied, "added", false),
            Err(err) => fail(json, &err),
        },
    )
}

fn list(store: &Client, json: bool, repo: Option<&str>, archived: bool) -> ExitCode {
    match store.list(ListFilter {
        repo: repo.map(str::to_owned),
        archived,
    }) {
        Ok(tasks) if json => crate::output::json(&ListDocument::new(&tasks)),
        Ok(tasks) if tasks.is_empty() => {
            outln!("No tasks. Add one with phux mission add \"<title>\".");
            ExitCode::SUCCESS
        }
        Ok(tasks) => {
            let rows: Vec<(String, &'static str, String)> = tasks
                .iter()
                .map(|task| {
                    (
                        task.alias.display(),
                        task.state.as_words(),
                        task.title.clone(),
                    )
                })
                .collect();
            let borrowed: Vec<(&str, &str, &str)> = rows
                .iter()
                .map(|row| (row.0.as_str(), row.1, row.2.as_str()))
                .collect();
            out!("{}", format_list(&borrowed));
            ExitCode::SUCCESS
        }
        Err(err) => fail(json, &err),
    }
}

fn show(store: &Client, json: bool, alias: &str) -> Result<ExitCode, ExitCode> {
    let alias = parse_alias(json, alias)?;
    Ok(match store.show(alias) {
        Ok(task) if json => crate::output::json(&ShowDocument::new(&task)),
        Ok(task) => {
            out!(
                "{}",
                format_show(
                    &task.alias.display(),
                    &task.title,
                    task.state.as_words(),
                    task.archived,
                    &task.description,
                    task.revision,
                )
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(json, &err),
    })
}

fn edit(
    store: &Client,
    json: bool,
    alias: &str,
    title: Option<&str>,
    description: Option<&str>,
    rev: &RevOpt,
    op: &OpOpt,
) -> Result<ExitCode, ExitCode> {
    if title.is_none() && description.is_none() {
        return Ok(fail(json, &phux_work::Error::EmptyEdit));
    }
    let alias = parse_alias(json, alias)?;
    let expected_revision = require_expected(store, json, &alias, rev.expected_revision)?;
    let operation_id = operation_id(json, op)?;
    Ok(
        match store.edit(EditObjective {
            alias,
            title: title.map(str::to_owned),
            description: description.map(str::to_owned),
            expected_revision,
            operation_id,
            actor: actor(),
        }) {
            Ok(applied) => emit_mutation(json, Verb::Edit, &applied, "updated", true),
            Err(err) => fail(json, &err),
        },
    )
}

fn set_archived(
    store: &Client,
    json: bool,
    alias: &str,
    rev: &RevOpt,
    op: &OpOpt,
    archive: bool,
) -> Result<ExitCode, ExitCode> {
    let alias = parse_alias(json, alias)?;
    let expected_revision = require_expected(store, json, &alias, rev.expected_revision)?;
    let operation_id = operation_id(json, op)?;
    let request = RevisionEdit {
        alias,
        expected_revision,
        operation_id,
        actor: actor(),
    };
    let result = if archive {
        store.archive(request)
    } else {
        store.restore(request)
    };
    Ok(match result {
        Ok(applied) if archive => emit_mutation(json, Verb::Archive, &applied, "archived", true),
        Ok(applied) => emit_mutation(json, Verb::Restore, &applied, "restored", true),
        Err(err) => fail(json, &err),
    })
}

fn emit_mutation(
    json: bool,
    verb: Verb,
    applied: &phux_work::Applied,
    human: &str,
    with_rev: bool,
) -> ExitCode {
    if json {
        crate::output::json(&MutationDocument::from_applied(verb, applied))
    } else if with_rev {
        outln!(
            "{human} {} (rev {})",
            applied.objective.alias.display(),
            applied.objective.revision
        );
        ExitCode::SUCCESS
    } else {
        let alias = applied.objective.alias.display();
        created!(alias, "{human} {alias}");
        ExitCode::SUCCESS
    }
}

fn require_expected(
    store: &Client,
    json: bool,
    alias: &Alias,
    expected: Option<u64>,
) -> Result<u64, ExitCode> {
    if let Some(expected) = expected {
        return Ok(expected);
    }
    match store.show(alias.clone()) {
        Ok(task) => Err(usage(
            json,
            &format!(
                "{} is at rev {}; rerun with --expected-revision {}",
                task.alias.display(),
                task.revision,
                task.revision
            ),
            "pass --expected-revision",
        )),
        Err(err) => Err(fail(json, &err)),
    }
}

pub(crate) fn operation_id(json: bool, op: &OpOpt) -> Result<OperationId, ExitCode> {
    op.operation_id
        .as_deref()
        .map_or_else(OperationId::generate, OperationId::parse)
        .map_err(|err| fail(json, &err))
}

fn parse_alias(json: bool, text: &str) -> Result<Alias, ExitCode> {
    Alias::parse(text).map_err(|err| fail(json, &err))
}

fn default_repo(json: bool) -> Result<String, ExitCode> {
    let cwd = std::env::current_dir().map_err(|err| {
        usage(
            json,
            &format!("could not read the current directory: {err}"),
            "pass --repo",
        )
    })?;
    if let Some(repo) = origin_repo(&cwd) {
        return Ok(repo);
    }
    let Some(name) = cwd.file_name().and_then(|name| name.to_str()) else {
        return Err(usage(
            json,
            "the current directory has no name to use as a repo id",
            "pass --repo",
        ));
    };
    Ok(name.to_owned())
}

/// The ADR-0168 project id when `dir` has an origin remote. A checkout with
/// no network remote, and a directory outside git, yield `None` so the caller
/// can use the directory name.
fn origin_repo(dir: &std::path::Path) -> Option<String> {
    let project = phux_client::project_identity::discover(dir, &super::ls::local_hostname(), None)?;
    if project.id.starts_with("path:") {
        return None;
    }
    Some(project.id)
}

pub(crate) fn actor() -> String {
    std::env::var("USER")
        .ok()
        .filter(|user| !user.is_empty() && user.len() <= 128 && !user.contains('\0'))
        .unwrap_or_else(|| "cli".to_owned())
}

mod presentation;
use presentation::{fail, format_list, format_show, usage};
pub(crate) use presentation::{report, report_as, report_code, report_with_recovery};
