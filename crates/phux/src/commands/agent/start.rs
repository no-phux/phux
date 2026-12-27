//! `phux agent start`: start an agent into an existing shell pane and
//! return once it is detected and ready for interactive input.
//!
//! It types one quoted command line into a pane whose child is a live shell
//! (checked against the server-published `phux.pane-occupant/v1` record
//! unless `--force`), sharing only the resolver with `phux launch`.
//!
//! Ready is the first detector publication after submit: an observed
//! transition off the `unknown` this verb binds, and reads back, before
//! typing. Before typing it also mints a delegated credential on the pane's
//! session and points the typed line's `PHUX_SOCKET` at it, so the agent
//! never runs on the caller's authority; a launch that fails before
//! anything is typed revokes it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use phux_agent_rules::explain::{self as agent_explain};
use phux_client::agent::document::{AgentStartDocument, V1};
use phux_client::agent_meta::ShellAvailability;

use crate::commands::json_err::{Refusal, codes};
use crate::commands::{json_err, sh_quote};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// Default readiness deadline, in seconds. Bounded (unlike `agent wait`)
/// because success *is* a readiness claim; detector latency alone is ~8.3 s
/// worst case (5 s re-identify + 3 s grace + one tick).
const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// The addressable agent-name grammar, as prose for the
/// refusal message.
const NAME_GRAMMAR: &str = "^[a-z][a-z0-9_-]{0,31}$";

/// Longest shell line this verb will type, in bytes: well inside ADR-0053's
/// `APPLY_INPUT` command-body cap (asserted below), so the batch limit can
/// never fail after a name is already bound.
const MAX_SHELL_LINE: usize = 4096;

const _: () = assert!(MAX_SHELL_LINE < phux_protocol::MAX_APPLY_INPUT_COMMAND_BODY);

/// Whether `name` is spellable under the addressable agent-name grammar
///, checked locally so a typo fails before any round trip.
#[must_use]
pub(super) fn is_addressable_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    if name.len() > 32 {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

/// Why a resolved launch cannot be typed as one shell line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ShellLineError {
    /// The integration resolved to no argv at all.
    Empty,
    /// An element carries a control character, so quoting cannot contain it —
    /// a newline in the line is a second command.
    Control {
        /// Zero-based index into the argv.
        index: usize,
        /// The offending element, as resolved.
        element: String,
    },
    /// An environment variable name is not a shell-safe identifier.
    EnvName(String),
    /// The assembled line is longer than [`MAX_SHELL_LINE`].
    TooLong {
        /// Length of the assembled line, in bytes.
        bytes: usize,
    },
}

/// Assemble the one shell line that starts the agent, every word quoted.
///
/// Environment goes through `env` rather than a `VAR=v cmd` prefix, which is
/// not valid fish. This is a shell-evaluation surface, so the refusals are
/// absolute rather than best effort.
pub(super) fn shell_line(
    argv: &[String],
    env: &BTreeMap<String, String>,
) -> Result<String, ShellLineError> {
    if argv.is_empty() {
        return Err(ShellLineError::Empty);
    }
    for (index, element) in argv.iter().enumerate() {
        if element.chars().any(char::is_control) {
            return Err(ShellLineError::Control {
                index,
                element: element.clone(),
            });
        }
    }
    let mut words: Vec<String> = Vec::with_capacity(argv.len().saturating_add(env.len() + 1));
    if !env.is_empty() {
        words.push("env".to_owned());
        for (key, value) in env {
            if key.is_empty()
                || !key
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                || key.starts_with(|ch: char| ch.is_ascii_digit())
            {
                return Err(ShellLineError::EnvName(key.clone()));
            }
            if value.chars().any(char::is_control) {
                return Err(ShellLineError::Control {
                    index: 0,
                    element: format!("{key}=<value>"),
                });
            }
            words.push(sh_quote(&format!("{key}={value}")));
        }
    }
    words.extend(argv.iter().map(|arg| sh_quote(arg)));
    let line = words.join(" ");
    if line.len() > MAX_SHELL_LINE {
        return Err(ShellLineError::TooLong { bytes: line.len() });
    }
    Ok(line)
}

/// Everything resolved before a socket is opened.
#[derive(Debug)]
pub(crate) struct Plan {
    /// Canonical detection-manifest kind slug.
    pub(crate) kind: String,
    /// The resolved argv the line runs; its shell line is checked here so
    /// every refusal it can raise happens before a round trip.
    argv: Vec<String>,
    /// The environment the line exports.
    env: BTreeMap<String, String>,
    pub(crate) resolved_cwd: PathBuf,
    pub(crate) integration_id: String,
    pub(crate) timeout: Duration,
}

/// Resolve the kind, the integration, and the shell line — all locally.
pub(crate) fn preflight(req: &StartRequest<'_>) -> Result<Plan, Refusal> {
    if !is_addressable_name(req.name) {
        return Err(Refusal::new(
            codes::INVALID_AGENT_NAME,
            format!("'{}' is not an addressable agent name", req.name),
            format!(
                "names this verb binds must match {NAME_GRAMMAR} so `%{}` can address the \
                 pane afterwards; `phux agent set` accepts any non-empty name",
                req.name
            ),
            EXIT_USAGE,
        ));
    }

    // A kind with no loaded manifest is never identified, so readiness is
    // unreachable; refuse before typing anything rather than time out after.
    let loaded = agent_explain::kinds();
    let kind = if req.no_wait {
        agent_explain::resolve_kind(req.kind).unwrap_or_else(|| req.kind.to_owned())
    } else if loaded.is_empty() {
        return Err(Refusal::new(
            codes::AGENT_DETECTION_UNAVAILABLE,
            "no agent detection manifests are loaded, so readiness can never be observed",
            "PHUX_AGENT_DETECT=0 disables detection entirely, and a platform with no \
             process introspection never identifies an agent; use `phux launch` / `phux \
             spawn`, which make no readiness promise, or `phux agent start --no-wait`",
            EXIT_USAGE,
        ));
    } else {
        agent_explain::resolve_kind(req.kind).ok_or_else(|| {
            Refusal::new(
                codes::UNSUPPORTED_AGENT_KIND,
                format!(
                    "no detection manifest for kind '{}', so this verb has no readiness \
                     contract to enforce",
                    req.kind
                ),
                format!(
                    "loaded kinds: {}; add one under $PHUX_AGENT_RULES_DIR, or use \
                     `--no-wait` to submit without a readiness claim (`phux launch` and \
                     `phux spawn` make none either)",
                    loaded.join(", ")
                ),
                EXIT_USAGE,
            )
        })?
    };

    let config_path = phux_config::loader::config_path();
    let workspace_cwd = std::env::current_dir().map_err(|err| {
        Refusal::new(
            json_err::codes::INTERNAL_ERROR,
            format!("could not read the current directory: {err}"),
            "run from a directory that exists",
            EXIT_FAILURE,
        )
    })?;
    // Pass the canonical kind, never `req.kind` as typed: an unclaimed kind
    // falls back to an integration id spelled like the kind.
    let resolved = phux_plugin::resolve_launch_for_kind(
        &config_path,
        req.integration,
        &kind,
        req.args,
        &workspace_cwd,
        phux_plugin::LaunchMode::Terminal,
    )
    .map_err(launch_refusal)?;
    let integration_id = resolved.integration_id.clone();
    let prepared = super::prepare_for_launch(&resolved).map_err(|err| {
        Refusal::new(
            codes::UNKNOWN_INTEGRATION,
            format!("could not prepare agent session for '{integration_id}': {err}"),
            "check the integration's `[session_identity]` block",
            EXIT_FAILURE,
        )
    })?;
    let argv = prepared
        .as_ref()
        .map_or(&resolved.argv, |session| &session.argv);
    let env = prepared
        .as_ref()
        .map_or_else(BTreeMap::new, |session| session.env.clone());
    shell_line(argv, &env).map_err(|err| shell_line_refusal(&integration_id, &err))?;

    Ok(Plan {
        kind,
        argv: argv.clone(),
        env,
        resolved_cwd: resolved.cwd.clone(),
        integration_id,
        timeout: Duration::from_secs(req.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS)),
    })
}

/// Render a [`phux_plugin::KindLaunchError`] as its refusal.
fn launch_refusal(err: phux_plugin::KindLaunchError) -> Refusal {
    match err {
        phux_plugin::KindLaunchError::Ambiguous { kind, claimants } => Refusal::new(
            codes::AMBIGUOUS_INTEGRATION,
            format!(
                "kind '{kind}' is claimed by more than one enabled integration: {}",
                claimants.join(", ")
            ),
            "pass `--integration ID` to say which one starts this agent",
            EXIT_USAGE,
        ),
        phux_plugin::KindLaunchError::Resolve {
            integration_id,
            source,
        } => Refusal::new(
            codes::UNKNOWN_INTEGRATION,
            format!("could not resolve integration '{integration_id}': {source}"),
            "`phux launch --list` enumerates launchable integrations; pass \
             `--integration ID`, or declare `[agent_identity] kind` in the \
             template so `--kind` resolves it by itself",
            EXIT_USAGE,
        ),
    }
}

/// Render a [`ShellLineError`] as its refusal.
fn shell_line_refusal(integration_id: &str, err: &ShellLineError) -> Refusal {
    let (message, remedy) = match err {
        ShellLineError::Empty => (
            format!("integration '{integration_id}' resolved to an empty launch command"),
            "the template's `[launch] command` must name a program".to_owned(),
        ),
        ShellLineError::Control { index, element } => (
            format!(
                "integration '{integration_id}' argv element {index} ('{element}') carries a \
                 control character and cannot be typed as one shell word"
            ),
            "a newline in a typed command line is a second command; fix the template, or \
             use `phux launch`, which spawns argv directly and needs no shell"
                .to_owned(),
        ),
        ShellLineError::EnvName(name) => (
            format!(
                "integration '{integration_id}' would export '{name}', which is not a shell \
                 identifier"
            ),
            "environment names must match [A-Za-z_][A-Za-z0-9_]*".to_owned(),
        ),
        ShellLineError::TooLong { bytes } => (
            format!(
                "integration '{integration_id}' resolves to a {bytes}-byte command line, over \
                 the {MAX_SHELL_LINE}-byte limit"
            ),
            "shorten the template's argv or the trailing `-- ARGS`".to_owned(),
        ),
    };
    Refusal::new(codes::INVALID_LAUNCH_ARGV, message, remedy, EXIT_USAGE)
}

pub(crate) fn shell_available(label: &str, availability: ShellAvailability) -> Result<(), Refusal> {
    match availability {
        ShellAvailability::Available => Ok(()),
        ShellAvailability::BusyProcess(foreground) => Err(Refusal::new(
            codes::AGENT_PANE_NOT_AVAILABLE,
            format!("{label} is running '{foreground}' in the foreground, not its pane shell"),
            "wait for the foreground job to finish, pick another pane, or pass `--force` if \
             you know the pane is free",
            EXIT_USAGE,
        )),
        ShellAvailability::BusyScreen => Err(Refusal::new(
            codes::AGENT_PANE_NOT_AVAILABLE,
            format!(
                "{label} is not sitting at its shell prompt — the cursor is not on a marked \
                 command line, so something else has the screen"
            ),
            "wait for the foreground job to finish, pick another pane, or pass `--force` if \
             you know the pane is free",
            EXIT_USAGE,
        )),
        ShellAvailability::Unanswerable => Err(Refusal::new(
            codes::AGENT_PANE_NOT_AVAILABLE,
            format!(
                "cannot establish that {label} is at an idle shell prompt: the pane reports \
                 no OSC-133 shell-integration marks"
            ),
            "phux refuses to type a launch command into a pane it cannot see the state of. \
             Enable your shell's OSC-133 integration, use `phux launch` (which spawns its \
             own pane and needs no precondition), or pass `--force`",
            EXIT_USAGE,
        )),
    }
}

pub(crate) fn submitted(req: &StartRequest<'_>, plan: &Plan, label: String) -> ExitCode {
    if req.json {
        return crate::output::json(&AgentStartDocument {
            schema_version: V1,
            terminal: label,
            name: req.name.to_owned(),
            kind: plan.kind.clone(),
            integration: plan.integration_id.clone(),
            started: true,
            ready: false,
            state: None,
            shell_check: None,
            readiness: None,
        });
    }
    created!(label, "{label}\t{}\t{}\tsubmitted", req.name, plan.kind);
    ExitCode::SUCCESS
}

mod request;
pub(crate) use request::StartRequest;

#[cfg(test)]
mod tests;
