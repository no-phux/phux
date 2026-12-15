//! `phux help`, the short and long help pages, and the help topics that
//! are not commands.

use std::process::ExitCode;

use crate::{Cli, environment, exit_codes, output};

/// The footer appended to the root long page by [`render_help_page`] (not
/// `after_help`, which would reflow its two columns). Its topics are answered
/// by [`help_topic`].
const ROOT_LEARN_MORE: &str = "\
Learn more:
  phux help all            Every command, including the ones not listed here
  phux <command> --help    Flags and examples for one command
  phux help targets        How TARGET names sessions, tabs, panes, agents
  phux help json           What --json prints, for scripts
  phux help remote         Run a command against another machine
  phux help environment    Environment variables phux reads
  phux help exit-codes     Exit statuses, for scripts
";

/// The `surface` a root verb declares to leave the root page: it is listed
/// by `phux help all` and keeps its own page, completions, and reference
/// section. The root page shows the verbs most sessions need.
pub(crate) const EXTENDED_SURFACE: &str = "extended";

/// The `phux help targets` topic: the selector grammar every TARGET-taking
/// verb shares. The sigils are the ones `selector::Selector` parses; the
/// help-inventory test that walks the parser keeps this list honest.
const TARGETS_HELP: &str = "\
TARGETS
  A TARGET names what a verb acts on. Every verb that takes one
  (kill, snapshot, send-keys, paste, run, wait, watch, resize, tag,
  take, give, signal, ask) reads the same grammar:

  name              A session by name             phux snapshot work
  name:T            Tab T of a session            phux kill work:1
  name:T.P          Pane P of tab T               phux send-keys work:1.0 C-c
  @N                A pane by id (`phux ls`)      phux run @7 \"cargo test\"
  host/@N           A pane on another machine     phux snapshot edge/@7
  #tag              Every pane carrying a tag     phux kill #build
  %agent            The pane an agent runs in     phux wait %reviewer
  ^key              A session or pane by key      phux kill ^3f9a2c
  .                 The focused pane              phux signal . kill

  A #tag reaches every pane carrying it in kill, tag, send-keys and
  paste. A verb that reads or drives one pane (snapshot, run, wait, ...)
  refuses a tag that matches several, naming them, so pick one by @N.
  `=` is reserved: it means the attached view's focus history, which a
  headless caller does not have, so the verbs refuse it and say so.
  Tab and pane numbers count from zero; a tab name works in place of T.
  A unique pane label set with rename also works as label or session:label.
  Session and tab names take precedence. If several panes match a label,
  qualify it by session or address one by @N.
  A key prefix (`phux ls -l` shows keys) needs six or more digits. A
  name that is also a registered host (`phux host ls`) dials that host
  from `phux attach`; pass `--socket` to force the local reading.
";

/// The `phux help json` topic: the contract every `--json` flag shares,
/// which its one-line flag description points at.
const JSON_HELP: &str = "\
JSON OUTPUT
  `--json` prints one versioned JSON document on stdout instead of text.
  Each document names its schema, so a script can check what it reads.

  On failure stdout stays empty and stderr carries one JSON error object
  with a stable `error.code` and a `remedy`; the exit status is the same
  as without `--json` (`phux help exit-codes`). Verbs that follow a
  stream (`watch`, `--follow`) print one JSON record per line instead of
  one document.

  Example:
    phux ls --json
";

/// The `phux help remote` topic: what `--remote HOST` does on every verb
/// that takes it, so each flag needs only one line.
const REMOTE_HELP: &str = "\
REMOTE
  `--remote HOST` runs a command against the phux server on another
  machine instead of the local socket, ssh-style: `--remote me@mini`.
  HOST is `[USER@]HOST[:PORT]`; PORT defaults to 8788.

  A host registered with `phux host add` is dialed directly. An
  unregistered one is paired over ssh first, except by `ls`, `version`,
  `whoami`, `doctor`, `upload`, `download`, and `--json` calls, which
  refuse it: register the host first. `--remote` cannot be combined
  with `--socket`.

  Examples:
    phux ls --remote me@mini
    phux kill --remote me@mini work:1
    phux host add me@mini
";

/// Deliberately small `phux -h` start-here view. `phux --help` owns the full
/// inventory; keeping the two surfaces distinct makes the first one useful.
pub(crate) const SHORT_HELP: &str = "A terminal multiplexer whose server you can drive from code.\n\n\
Usage: phux [OPTIONS] [COMMAND]\n\n\
Start here:\n  \
  phux                     Attach to your session (starts phux if needed)\n  \
  phux new NAME            Create and attach to a session\n  \
  phux ls                  List sessions\n  \
  phux spawn -- COMMAND    Create a pane without attaching\n  \
  phux snapshot TARGET     Read a pane\n  \
  phux send-keys TARGET K  Send input to a pane\n  \
  phux host add me@HOST    Reach another machine over ssh\n  \
  phux agent list          See agents and their current state\n  \
  phux api list            Discover the connected server's public operations\n  \
  phux --skill             Teach an agent how to drive phux\n\n\
Run `phux --help` for the main commands, `phux help all` for every command,\n\
or `phux <command> --help` for details.\n";

pub(crate) fn short_help_requested() -> bool {
    short_help_requested_in(std::env::args_os().skip(1))
}

pub(crate) fn short_help_requested_in<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut args = args.into_iter();
    let mut requested = false;
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if arg == "-h" {
            requested = true;
        } else if arg == "--socket" || arg == "--rec" || arg == "--color" {
            if args.next().is_none() {
                return false;
            }
        } else if !arg.to_string_lossy().starts_with("--socket=")
            && !arg.to_string_lossy().starts_with("--rec=")
            && !arg.to_string_lossy().starts_with("--color=")
        {
            return false;
        }
    }
    requested
}

/// The names (and aliases) `phux help <topic>` answers: pages that are not
/// commands.
const HELP_TOPICS: &[(&str, &[&str])] = &[
    ("all", &["commands"]),
    ("targets", &["target", "selectors", "selector"]),
    ("json", &[]),
    ("remote", &["remotes"]),
    ("environment", &["env", "environment-variables"]),
    ("exit-codes", &["exit-status", "exit-code", "exit"]),
];

/// Every topic's canonical name, in the order `phux help` lists them.
#[cfg(test)]
pub(crate) fn topic_names() -> Vec<&'static str> {
    HELP_TOPICS.iter().map(|(name, _)| *name).collect()
}

/// Render one help topic by name or alias, or `None` for a word that is
/// not a topic.
pub(crate) fn help_topic(word: &str) -> Option<String> {
    let (topic, _) = HELP_TOPICS
        .iter()
        .find(|(name, aliases)| *name == word || aliases.contains(&word))?;
    Some(match *topic {
        "all" => render_inventory(usage::help::Style::PLAIN),
        "targets" => TARGETS_HELP.to_owned(),
        "json" => JSON_HELP.to_owned(),
        "remote" => REMOTE_HELP.to_owned(),
        "environment" => environment::environment_section(),
        "exit-codes" => {
            let mut page = exit_codes::exit_status_section();
            page.push('\n');
            page
        }
        _ => return None,
    })
}

/// Answer `phux help` and `phux help <topic>` before the parser runs;
/// `phux help <verb>` is rewritten by `rewrite_help_verb`, and anything else is
/// refused naming the topics.
pub(crate) fn help_request(args: &[std::ffi::OsString]) -> Option<ExitCode> {
    let at = help_word_index(args)?;
    let Some(word) = args.get(at + 1) else {
        if let Some(page) = render_help_page(Cli::spec().root.cmd, true, help_style()) {
            output::bytes(page.as_bytes());
        }
        return Some(ExitCode::SUCCESS);
    };
    let word = word.to_string_lossy();
    if word == "all" || word == "commands" {
        output::bytes(render_inventory(help_style()).as_bytes());
        return Some(ExitCode::SUCCESS);
    }
    if let Some(page) = help_topic(&word) {
        output::bytes(page.as_bytes());
        return Some(ExitCode::SUCCESS);
    }
    if is_top_level_verb(&word) || word.starts_with('-') {
        return None;
    }
    let topics: Vec<&str> = HELP_TOPICS.iter().map(|(name, _)| *name).collect();
    error!("no command or help topic named `{word}`");
    let near = crate::parse_hints::help_suggestions(&word, &topics);
    if let Some(suggestion) =
        crate::parse_hints::similar_hint("command or topic", "commands or topics", &near)
    {
        hint!("{suggestion}");
    }
    hint!("topics: {}; commands: see `phux --help`", topics.join(", "));
    Some(ExitCode::from(2))
}

/// Whether `word` names a top-level verb or one of its aliases, hidden or
/// visible: `phux help stdio-bridge` should render that page even though
/// the inventory does not advertise it.
pub(crate) fn is_top_level_verb(word: &str) -> bool {
    Cli::spec()
        .root
        .subcommands
        .iter()
        .any(|sub| sub.cmd.name == word || sub.cmd.aliases.contains(&word))
}

/// `phux help <verb> [<sub>...]` becomes `phux <verb> [<sub>...] --help`,
/// so the parser answers it with the verb's own page. Only the exact
/// leading `help` word is rewritten; a bare `phux help` and the topics
/// were already answered by [`help_request`].
pub(crate) fn rewrite_help_verb(mut raw: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    if let Some(at) = help_word_index(&raw[1..])
        && raw.len() > at + 2
    {
        raw.remove(at + 1);
        raw.push("--help".into());
    }
    raw
}

/// Where the `help` word sits in argv (after the binary), looking past a
/// leading global `--socket PATH` or `--color WHEN` the way `-h`
/// detection does, so `phux --socket X help ls` reads the same as `phux
/// help ls`. `None` when the first verb-position word is anything else.
pub(crate) fn help_word_index(args: &[std::ffi::OsString]) -> Option<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        if arg == "help" {
            return Some(at);
        }
        if arg == "--socket" || arg == "--color" {
            at += 2;
        } else if arg.to_string_lossy().starts_with("--socket=")
            || arg.to_string_lossy().starts_with("--color=")
        {
            at += 1;
        } else {
            return None;
        }
    }
    None
}

/// The colour policy for help on stdout: coloured on a terminal (or under
/// `CLICOLOR_FORCE`), plain in a pipe or under `NO_COLOR`, with a quiet
/// bold/cyan palette.
pub(crate) fn help_style() -> usage::help::Style {
    use usage::help::{Palette, Style};
    let style = if output::color_enabled(std::io::IsTerminal::is_terminal(&std::io::stdout())) {
        Style::COLOURED
    } else {
        Style::PLAIN
    };
    style.palette(
        Palette::DEFAULT
            .heading("bold")
            .command("cyan+bold")
            .option("cyan+bold")
            .metavar("cyan"),
    )
}

/// Render one command's help page. Every help surface (`--help`, `phux
/// help`, the generated reference) goes through here so they agree; the
/// root page lists only the verbs not on the [`EXTENDED_SURFACE`], and its
/// long form gains [`ROOT_LEARN_MORE`], appended rather than declared as
/// `after_help` because the renderer would reflow its columns.
pub(crate) fn render_help_page(
    cmd: &usage::Command<'_>,
    long: bool,
    style: usage::help::Style,
) -> Option<String> {
    if std::ptr::eq(cmd, Cli::spec().root.cmd) {
        return render_root_page(root_page_spec(), long, style);
    }
    Some(bare_required_flags(&usage::help::render_styled(
        Cli::spec(),
        cmd,
        long,
        style,
    )?))
}

/// The full grouped inventory `phux help all` prints: the root page with
/// every visible verb, extended ones included.
pub(crate) fn render_inventory(style: usage::help::Style) -> String {
    render_root_page(Cli::spec(), true, style).unwrap_or_default()
}

/// Render the root page from `spec`, with the Learn more footer on the
/// long page.
fn render_root_page(
    spec: &usage::spec::Spec<'_>,
    long: bool,
    style: usage::help::Style,
) -> Option<String> {
    let mut page = bare_required_flags(&usage::help::render_styled(
        spec,
        Cli::spec().root.cmd,
        long,
        style,
    )?);
    if !long {
        return Some(page);
    }
    page.push('\n');
    // Colour is decided by the style, not the palette: a palette on a
    // plain style still renders plain.
    if style.palette(usage::help::Palette::DEFAULT) == usage::help::Style::PLAIN {
        page.push_str(ROOT_LEARN_MORE);
    } else {
        // The same weight the palette gives every other heading.
        let (heading, rest) = ROOT_LEARN_MORE
            .split_once('\n')
            .unwrap_or((ROOT_LEARN_MORE, ""));
        page.push_str("\x1b[1m");
        page.push_str(heading);
        page.push_str("\x1b[0m\n");
        page.push_str(rest);
    }
    Some(page)
}

/// Whether a root verb is listed only by `phux help all`.
pub(crate) fn is_extended(sub: &usage::spec::CommandMeta<'_>) -> bool {
    sub.extra.surface == Some(EXTENDED_SURFACE)
}

/// The spec the root page renders from: [`Cli::spec`] with every
/// [`EXTENDED_SURFACE`] verb hidden from the root's command list. Only the
/// root page reads it, so the verbs keep their pages, completions, and
/// parse table; the renderer finds a command by address, which the copies
/// keep.
fn root_page_spec() -> &'static usage::spec::Spec<'static> {
    static SPEC: std::sync::OnceLock<usage::spec::Spec<'static>> = std::sync::OnceLock::new();
    SPEC.get_or_init(|| {
        let full = Cli::spec();
        let subcommands: Vec<&'static usage::spec::CommandMeta<'static>> = full
            .root
            .subcommands
            .iter()
            .map(|&sub| {
                if is_extended(sub) {
                    &*Box::leak(Box::new(usage::spec::CommandMeta { hide: true, ..*sub }))
                } else {
                    sub
                }
            })
            .collect();
        let root = Box::leak(Box::new(usage::spec::CommandMeta {
            subcommands: Box::leak(subcommands.into_boxed_slice()),
            ..*full.root
        }));
        usage::spec::Spec { root, ..*full }
    })
}

/// Rewrite the `Usage:` block of rendered help or a parse failure so a
/// required flag reads the way it is typed, `--route <NAME>`. usage-rs
/// angles it like a required argument (`<--route <NAME>>`), which reads as
/// a positional; a flag listed without brackets is already required, as
/// `[--json]` beside it says.
pub(crate) fn bare_required_flags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_usage = false;
    for line in text.split_inclusive('\n') {
        in_usage = is_usage_line(line, in_usage);
        if in_usage {
            out.push_str(&unangle_flags(line));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Whether `line` opens the `Usage:` block, or continues one: usage-rs
/// aligns each further synopsis under the first, seven columns in.
fn is_usage_line(line: &str, in_usage: bool) -> bool {
    let line = skip_ansi(line);
    line.starts_with("Usage:") || (in_usage && line.starts_with("       ") && line.trim() != "")
}

/// Drop the angle brackets around each flag in one synopsis line, keeping
/// those around values and positionals (`<NAME>`, `<-- COMMAND>`).
fn unangle_flags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    // One entry per open `<`: whether it was dropped, so its `>` is too.
    let mut dropped = Vec::new();
    for (at, c) in line.char_indices() {
        match c {
            '<' => {
                let flag = opens_flag(&line[at + 1..]);
                dropped.push(flag);
                if !flag {
                    out.push(c);
                }
            }
            '>' if dropped.pop().unwrap_or(false) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Whether `text` (what follows a `<`) starts with a flag spelling such as
/// `--route` or `-r`, colour codes aside.
fn opens_flag(text: &str) -> bool {
    let text = skip_ansi(text);
    let name = text.strip_prefix("--").or_else(|| text.strip_prefix('-'));
    name.is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

/// `text` past any leading SGR colour sequences (`ESC [ ... m`).
fn skip_ansi(mut text: &str) -> &str {
    while let Some(rest) = text.strip_prefix("\x1b[") {
        let Some(end) = rest.find('m') else {
            return text;
        };
        text = &rest[end + 1..];
    }
    text
}
