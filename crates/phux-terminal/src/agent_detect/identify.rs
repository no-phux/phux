//! Which agent binary is running in a pane, from the kernel's
//! foreground process group rather than the spoofable title.
//!
//! Agents ship as native binaries or scripts under a runtime, so wrappers
//! are unwrapped and matching is two-tiered ([`foreground_occupancy`]).
//! [`Occupancy`] is three-valued: "asked and nothing matched" is evidence,
//! "could not ask" is not. An [`Occupant`] pairs the pgid with the leader's
//! start time, queried only for agents, so a recycled pgid is a new
//! occupant; an unreadable start time is never evidence of change.

use super::rules::RuleSet;
use phux_resource::proc_query;

/// Interpreters that host an agent; the agent's name is later in argv.
const RUNTIME_WRAPPERS: [&str; 14] = [
    "node", "nodejs", "bun", "deno", "python", "python3", "sh", "bash", "zsh", "fish", "env",
    "npx", "uv", "uvx",
];
/// A longer file name than this is not worth the room on the wire.
const MAX_SCRIPT_NAME: usize = 64;
/// What a script's file name ends in, where nothing else tells it from a
/// flag's value.
const SCRIPT_FILES: [&str; 9] = [
    ".sh", ".py", ".js", ".mjs", ".cjs", ".ts", ".mts", ".tsx", ".jsx",
];
const PANE_SHELLS: [&str; 4] = ["sh", "bash", "zsh", "fish"];

/// Suffixes stripped from a script name before matching (`cli.js` -> `cli`).
const SCRIPT_SUFFIXES: [&str; 5] = [".js", ".mjs", ".cjs", ".py", ".ts"];

/// A foreground occupant: pgid plus leader start time. The pgid alone is a
/// recycled integer, so the pair is the identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Occupant {
    /// The process group we successfully looked at.
    pub(crate) pgid: i32,
    /// Leader start time in a platform unit, compared only for equality;
    /// `None` when the query failed or is unsupported.
    pub(crate) started: Option<u64>,
}

impl Occupant {
    /// Build an occupant (tests state explicit pairs).
    pub(crate) const fn new(pgid: i32, started: Option<u64>) -> Self {
        Self { pgid, started }
    }

    /// Whether two readings are the same occupant: different pgids never
    /// are; equal pgids are unless both start times are known and differ.
    /// An unknown start time is not evidence of a restart.
    pub(crate) const fn same(self, other: Self) -> bool {
        if self.pgid != other.pgid {
            return false;
        }
        match (self.started, other.started) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => true,
        }
    }
}

/// Who owns a pane's foreground process group, as far as the kernel said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Occupancy {
    /// Not answered (no fd, or the pgid/argv read failed). Not evidence;
    /// callers hold their beliefs.
    Unresolved,
    /// The foreground runs something matching no manifest: positive evidence
    /// that no known agent is there.
    Vacant {
        /// The process group looked at (not compared, so no start time).
        pgid: i32,
    },
    /// Resolved: an agent of `kind` owns the foreground pgid.
    Agent {
        /// Open-vocabulary kind slug, e.g. `"claude"`.
        kind: String,
        /// Who runs it (start-time paired).
        occupant: Occupant,
    },
}

pub(crate) use phux_terminal_api::agent_detect::PaneOccupant;

impl Occupancy {
    /// The pgid this answer is about; `None` when unresolved (the cheap
    /// probe compares it).
    pub(crate) const fn pgid(&self) -> Option<i32> {
        match self {
            Self::Unresolved => None,
            Self::Vacant { pgid } => Some(*pgid),
            Self::Agent { occupant, .. } => Some(occupant.pgid),
        }
    }
}

/// The cheap half of [`foreground_occupancy`]: `tcgetpgrp` only, polled
/// every tick so the argv read happens only when the pgid moved.
pub(crate) fn foreground_pgid(master_fd: Option<i32>) -> Option<i32> {
    proc_query::foreground_pgid(master_fd?)
}

/// Who occupies the foreground of this PTY: `tcgetpgrp`, then that
/// process's argv, then two-tier matching.
///
/// Tier 1 matches the basename of `argv[0]` (script suffix stripped), and
/// of every later argument behind a [runtime wrapper](RUNTIME_WRAPPERS).
/// Tier 2 matches path components of unambiguous program paths (`argv[0]`
/// with a `/`, or a wrapper argument with a script suffix), catching
/// `node .../claude-code/cli.js` and version-named installs. Plain string
/// arguments are never split, so `sh -c 'cd ~/.claude/foo'` is not an
/// agent.
#[cfg(test)]
pub(crate) fn foreground_occupancy(master_fd: Option<i32>, rules: &RuleSet) -> Occupancy {
    foreground_observation(master_fd, None, rules).0
}

/// Resolve agent identity and pane-shell availability from one process query.
pub(crate) fn foreground_observation(
    master_fd: Option<i32>,
    pane_child_pid: Option<i32>,
    rules: &RuleSet,
) -> (Occupancy, Option<PaneOccupant>) {
    let Some(fd) = master_fd else {
        return (Occupancy::Unresolved, None);
    };
    let Some(pgid) = proc_query::foreground_pgid(fd) else {
        return (Occupancy::Unresolved, None);
    };
    let Some(argv) = proc_query::process_argv(pgid) else {
        return (Occupancy::Unresolved, None);
    };
    let kind = kind_from_argv(&argv, rules);
    let mut pane_occupant = pane_occupant(pgid, pane_child_pid, &argv, kind.as_deref());
    // ponytail: walks the pane's tree each full recheck (5 s); scope it to
    // idle panes if that ever shows in the detector's perf budget.
    pane_occupant.background =
        proc_query::background_descendant(pane_child_pid.unwrap_or(pgid), pgid);
    if !pane_occupant.is_pane_shell {
        pane_occupant.since = proc_query::process_start_ms(pgid).map(|ms| ms / 1000);
    }
    let occupancy = kind.map_or(Occupancy::Vacant { pgid }, |kind| {
        Occupancy::Agent {
            kind,
            // Only agents pay for the start-time query.
            occupant: Occupant::new(pgid, phux_resource::proc_query::process_start_time(pgid)),
        }
    });
    (occupancy, Some(pane_occupant))
}

/// The record for the group `argv` leads. A [runtime
/// wrapper](RUNTIME_WRAPPERS) hosting an agent of `kind` (`phux launch`'s
/// `sh phux-agent-wrap.sh -- claude`, `node …/claude-code/cli.js`) is that
/// agent's foreground, so the pane is named after the agent, not its host.
fn pane_occupant(
    pgid: i32,
    pane_child_pid: Option<i32>,
    argv: &[String],
    kind: Option<&str>,
) -> PaneOccupant {
    let leader = argv.first().map_or("", String::as_str);
    let leader = basename(leader).trim_start_matches('-');
    let is_pane_shell = pane_child_pid == Some(pgid) && is_interactive_shell(argv);
    let foreground = kind
        .filter(|_| is_runtime_wrapper(leader))
        .unwrap_or(leader);
    PaneOccupant {
        is_pane_shell,
        foreground: foreground.to_owned(),
        script: (kind.is_none() && !is_pane_shell)
            .then(|| script_name(argv))
            .flatten(),
        host: !is_pane_shell && is_runtime_wrapper(leader),
        group: pgid,
        ..PaneOccupant::default()
    }
}

/// The file name of the script an interpreter was started with, or the name
/// after `run` or `-m`. Only that name: folders and arguments may be private,
/// so where a flag leaves it open which word is the script, there is none.
/// None also when it runs a string of code or its own input.
fn script_name(argv: &[String]) -> Option<String> {
    let leader = basename(argv.first()?).trim_start_matches('-');
    // `env` becomes the program, and what comes first may be `TOKEN=...`.
    if !RUNTIME_WRAPPERS.contains(&leader) || leader == "env" {
        return None;
    }
    let mut words = argv.iter().skip(1).map(String::as_str).peekable();
    if ["bun", "deno", "uv"].contains(&leader) {
        words.next_if_eq(&"run");
    }
    let mut unsure = false;
    while let Some(flag) = words.next_if(|arg| arg.starts_with(['-', '+'])) {
        match after_flag(leader, flag)? {
            AfterFlag::Script => {}
            AfterFlag::Value => drop(words.next()),
            AfterFlag::Unsure => unsure = true,
            AfterFlag::Operand => {
                unsure = false;
                break;
            }
        }
    }
    let word = words.next()?;
    let name = basename(word);
    let is_script = !unsure || SCRIPT_FILES.iter().any(|suffix| name.ends_with(suffix));
    let is_plain =
        (1..=MAX_SCRIPT_NAME).contains(&name.len()) && !name.chars().any(char::is_control);
    // An address can carry a password.
    (is_script && is_plain && !word.contains("://")).then(|| name.to_owned())
}

/// What the word after an interpreter's flag is.
enum AfterFlag {
    /// The script, or another flag.
    Script,
    /// The flag's value.
    Value,
    /// Either of these.
    Unsure,
    /// The script or module, also if it looks like a flag.
    Operand,
}

/// None when no script follows at all: code, or the program's own input.
fn after_flag(leader: &str, flag: &str) -> Option<AfterFlag> {
    if flag == "-" || runs_a_string(leader, flag) {
        return None;
    }
    if flag == "--" {
        return Some(AfterFlag::Operand);
    }
    if flag.starts_with("--") {
        return Some(AfterFlag::Unsure);
    }
    match leader {
        "sh" | "bash" | "zsh" if flag.contains('s') => None,
        "sh" | "bash" | "zsh" if flag.contains(['o', 'O']) => Some(AfterFlag::Value),
        "sh" | "bash" | "zsh" => Some(AfterFlag::Script),
        "python" | "python3" => after_python_flag(flag),
        _ => Some(AfterFlag::Unsure),
    }
}

/// `-W` and `-X` take a value and `-m` a module, in the same word or the next.
fn after_python_flag(flag: &str) -> Option<AfterFlag> {
    let Some(at) = flag.find(['W', 'X', 'm']) else {
        return Some(AfterFlag::Script);
    };
    let is_last = at + 1 == flag.len();
    match (flag[at..].starts_with('m'), is_last) {
        (true, true) => Some(AfterFlag::Operand),
        (true, false) => None,
        (false, true) => Some(AfterFlag::Value),
        (false, false) => Some(AfterFlag::Script),
    }
}

/// `bash -lc CODE`, `python -c CODE`, `node -e CODE`, `node --eval=CODE`.
fn runs_a_string(leader: &str, flag: &str) -> bool {
    if let Some(long) = flag.strip_prefix("--") {
        return ["command", "eval", "print"]
            .iter()
            .any(|word| long.starts_with(word));
    }
    if PANE_SHELLS.contains(&leader) || leader.starts_with("python") {
        flag.contains('c')
    } else {
        flag.contains(['e', 'p'])
    }
}

/// Whether a shell argument leaves it interactive: a flag, but not `-c` (in
/// any short cluster) or `--command`. A script operand (`sh deploy.sh`) or a
/// command string is a program the shell runs, waiting on its own input.
fn interactive_flag(arg: &str) -> bool {
    arg.strip_prefix("--").map_or_else(
        || arg.starts_with('-') && !arg.contains('c'),
        |long| !long.starts_with("command"),
    )
}

/// Whether `argv` starts a shell that a person types into, not one that runs a
/// script or a string.
pub(crate) fn is_interactive_shell(argv: &[String]) -> bool {
    let leader = argv.first().map_or("", String::as_str);
    PANE_SHELLS.contains(&basename(leader).trim_start_matches('-'))
        && argv.iter().skip(1).all(|arg| interactive_flag(arg))
}

/// Whether `argv` is an agent for sure, so that a person's answer may be typed
/// for it. A shell or a console would run it, and may have an agent's name only
/// from a folder or from a file it reads.
pub(crate) fn is_agent_for_sure(argv: &[String], rules: &RuleSet) -> bool {
    let Some((first, rest)) = argv.split_first() else {
        return false;
    };
    if !is_runtime_wrapper(first) {
        let name = strip_script_suffix(basename(first));
        return rules.kind_for_binary(name).is_some();
    }
    let is_shell = PANE_SHELLS.contains(&basename(first).trim_start_matches('-'));
    let mut flags = rest.iter().take_while(|arg| arg.starts_with('-'));
    let is_console =
        flags.any(|flag| is_shell || !flag.starts_with("--") || flag == "--interactive");
    // Its own folder says nothing of what it runs.
    let named = std::iter::once(basename(first).to_owned());
    let named: Vec<_> = named.chain(rest.iter().cloned()).collect();
    !is_console && kind_from_argv(&named, rules).is_some()
}

/// The pure rule-matching core of [`foreground_occupancy`].
pub(crate) fn kind_from_argv(argv: &[String], rules: &RuleSet) -> Option<String> {
    let first = argv.first()?;

    if let Some(kind) = match_program(first, rules) {
        return Some(kind);
    }

    // `argv[0]` is only a host: keep looking.
    if !is_runtime_wrapper(first) {
        return None;
    }
    for arg in argv.iter().skip(1) {
        // Flags never name the program.
        if arg.starts_with('-') {
            continue;
        }
        if let Some(kind) = match_program(arg, rules) {
            return Some(kind);
        }
    }
    None
}

/// Match one program-shaped argument: tier 1 on its basename, tier 2 on its
/// path components when it is a program path.
fn match_program(arg: &str, rules: &RuleSet) -> Option<String> {
    let base = strip_script_suffix(basename(arg));
    if let Some(kind) = rules.kind_for_binary(base) {
        return Some(kind.to_owned());
    }
    if !is_program_path(arg) {
        return None;
    }
    arg.split('/')
        .filter(|part| !part.is_empty())
        .find_map(|part| rules.kind_for_binary(strip_script_suffix(part)))
        .map(str::to_owned)
}

/// Whether `arg` is a program path: contains `/`, no whitespace.
fn is_program_path(arg: &str) -> bool {
    arg.contains('/') && !arg.chars().any(char::is_whitespace)
}

/// The trailing path component of `arg`.
fn basename(arg: &str) -> &str {
    arg.rsplit('/').next().unwrap_or(arg)
}

/// Strip a known script suffix, if present.
fn strip_script_suffix(name: &str) -> &str {
    for suffix in SCRIPT_SUFFIXES {
        if let Some(stem) = name.strip_suffix(suffix) {
            return stem;
        }
    }
    name
}

/// Whether `arg` names an interpreter rather than an agent.
fn is_runtime_wrapper(arg: &str) -> bool {
    // A login shell arrives as `-zsh`.
    let name = basename(arg).trim_start_matches('-');
    RUNTIME_WRAPPERS.contains(&name)
}

#[cfg(test)]
mod tests;
