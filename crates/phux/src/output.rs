//! Stdout for the `phux` binary: the one place that handles a reader
//! hanging up (`phux snapshot work | head`). `println!` panics on `EPIPE`;
//! every stdout write here goes through `outln!`, `out!`, or `bytes`, and the
//! crate carries no `clippy::print_stdout` allow, so a stray `println!` fails
//! lint. Human diagnostics use explicit severity macros; raw stderr is reserved
//! for protocol documents, pass-through logs, prompts, and terminal control.

use std::fmt;
use std::io::{self, ErrorKind, Write};
use std::process::{self, ExitCode};

/// Status handed to the OS when a write fails for a reason that is *not* the
/// reader leaving. Mirrors `ExitCode::FAILURE`, which these paths cannot
/// return — see `give_up` for why they exit instead of propagating.
const EXIT_WRITE_FAILED: i32 = 1;

mod machine;
mod report;

pub(crate) use machine::{error_document, finish};
pub(crate) use report::prose_as_json;

/// Note that the verb is writing its stdout document (see [`machine`]).
fn writing() {
    if machine::holding() {
        machine::started_stdout();
    }
}

/// Write `args` to stdout, then a newline. Backs `outln!`.
pub(crate) fn line(args: fmt::Arguments<'_>) {
    if report::capturing() {
        report::capture(&format!("{args}\n"));
        return;
    }
    writing();
    // One lock for the payload and its newline so a line can never be split
    // by another writer. The verbs are single-threaded today; taking the
    // lock explicitly costs nothing and removes the question.
    let mut out = io::stdout().lock();
    settle(out.write_fmt(args).and_then(|()| out.write_all(b"\n")));
}

/// Write `args` to stdout with no trailing newline. Backs `out!`.
pub(crate) fn fragment(args: fmt::Arguments<'_>) {
    if report::capturing() {
        report::capture(&args.to_string());
        return;
    }
    writing();
    let mut out = io::stdout().lock();
    settle(out.write_fmt(args));
}

/// Write raw bytes to stdout (payloads rendered elsewhere).
pub(crate) fn bytes(buf: &[u8]) {
    if report::capturing() {
        report::capture(&String::from_utf8_lossy(buf));
        return;
    }
    writing();
    let mut out = io::stdout().lock();
    settle(out.write_all(buf));
}

/// Write raw bytes to stdout and flush now: `phux play` feeds a PTY, and a
/// line-buffered partial line (a prompt) would paint late.
pub(crate) fn bytes_now(buf: &[u8]) {
    writing();
    // One lock for the write and the flush: a second `stdout().lock()` would
    // be a second chance for another writer to interleave between a chunk
    // and the flush that reveals it.
    let mut out = io::stdout().lock();
    settle(out.write_all(buf).and_then(|()| out.flush()));
}

/// Turn a stdout write result into the process outcome: a closed reader
/// exits 0, anything else is one stderr line and a failing status.
fn settle(result: io::Result<()>) {
    let Err(err) = result else { return };
    if err.kind() == ErrorKind::BrokenPipe {
        give_up();
    }
    // A real failure (full disk, `EIO`): one stderr line and a failing status.
    diagnostic(
        Severity::Error,
        format_args!("cannot write to stdout: {err}"),
    );
    finish(ExitCode::from(1));
    process::exit(EXIT_WRITE_FAILED);
}

/// End the process because stdout's reader is gone.
fn give_up() -> ! {
    process::exit(0)
}

/// `println!` that treats a closed reader as a clean exit instead of a
/// panic. Identical formatting surface; use it everywhere `println!` would
/// have gone.
macro_rules! outln {
    () => {
        $crate::output::line(::core::format_args!(""))
    };
    ($($arg:tt)*) => {
        $crate::output::line(::core::format_args!($($arg)*))
    };
}

/// `print!` that treats a closed reader as a clean exit. Line-buffered, like
/// `print!`.
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::output::fragment(::core::format_args!($($arg)*))
    };
}

/// `outln!` for a verb that created something: the sentence on a
/// terminal, only the id (the first argument) when piped. See [`created`].
macro_rules! created {
    ($id:expr, $($arg:tt)*) => {
        $crate::output::created(&$id, ::core::format_args!($($arg)*))
    };
}

/// Print `value` as one pretty-printed JSON document. phux's own documents
/// always serialize, so a failure is reported as a bug on the `--json` error
/// contract.
pub(crate) fn json(value: &impl serde::Serialize) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(rendered) => {
            outln!("{rendered}");
            ExitCode::SUCCESS
        }
        Err(err) => crate::commands::json_err::Refusal::new(
            crate::commands::json_err::codes::JSON_SERIALIZE,
            format!("could not render JSON: {err}"),
            "this is a phux bug; run `phux doctor` and report it",
            1,
        )
        .emit(true),
    }
}

/// Report something a verb created. On a terminal, `sentence` (what was
/// made and what to do next). Piped, only `id`, so `P=$(phux spawn ...)`
/// captures `@7`; the sentence then goes to stderr as an `info` line, and
/// only when a person is watching it.
pub(crate) fn created(id: &str, sentence: fmt::Arguments<'_>) {
    use std::io::IsTerminal as _;
    let stdout_terminal = io::stdout().is_terminal();
    line(format_args!(
        "{}",
        created_stdout(stdout_terminal, id, sentence)
    ));
    if !stdout_terminal && io::stderr().is_terminal() {
        diagnostic(Severity::Info, sentence);
    }
}

/// The stdout half of [`created`].
fn created_stdout(stdout_terminal: bool, id: &str, sentence: fmt::Arguments<'_>) -> String {
    if stdout_terminal {
        sentence.to_string()
    } else {
        id.to_owned()
    }
}

/// `value` as a quoted value for human text: `'value'`, with control and
/// bidi characters escaped. The one quoting style every crate shares; see
/// [`phux_protocol::text::quoted`].
pub(crate) fn quoted(value: impl fmt::Display) -> String {
    phux_protocol::text::quoted(value)
}

/// Semantic human labels, never inferred from rendered messages.
#[derive(Clone, Copy)]
pub(crate) enum Severity {
    Error,
    Warn,
    Info,
    Ok,
}

impl Severity {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Ok => "ok",
        }
    }

    const fn style(self) -> anstyle::Style {
        use anstyle::AnsiColor;
        let color = match self {
            Self::Error => AnsiColor::Red,
            Self::Warn => AnsiColor::Yellow,
            Self::Info => AnsiColor::Cyan,
            Self::Ok => AnsiColor::Green,
        };
        anstyle::Style::new().fg_color(Some(anstyle::Color::Ansi(color)))
    }
}

/// The global `--color WHEN` flag: `auto` follows the environment and the
/// stream, `always` and `never` override both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ColorWhen {
    /// Colour a terminal, unless `NO_COLOR`, `CLICOLOR` or `TERM` say not.
    #[default]
    Auto,
    /// Colour even when piped, and even under `NO_COLOR`.
    Always,
    /// Never colour.
    Never,
}

impl ColorWhen {
    /// The word `--color` takes, or `None` for any other.
    pub(crate) fn parse(word: &str) -> Option<Self> {
        match word {
            "auto" => Some(Self::Auto),
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            _ => None,
        }
    }
}

/// The `--color` this process was given. Read from argv rather than the
/// parsed command line, so a usage error and `-h` honour it too.
fn color_when() -> ColorWhen {
    static WHEN: std::sync::OnceLock<ColorWhen> = std::sync::OnceLock::new();
    *WHEN.get_or_init(|| color_when_in(crate::argv::argv().iter().skip(1).cloned()))
}

/// The last `--color WHEN` or `--color=WHEN` before `--`; `auto` when there
/// is none or its value is not one of the three (the parser reports that).
pub(crate) fn color_when_in<I, S>(args: I) -> ColorWhen
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut when = ColorWhen::Auto;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if arg == "--" {
            break;
        }
        let value = if arg == "--color" {
            args.next().map(|value| value.as_ref().to_os_string())
        } else {
            arg.to_str()
                .and_then(|arg| arg.strip_prefix("--color="))
                .map(std::ffi::OsString::from)
        };
        if let Some(value) = value {
            when = value
                .to_str()
                .and_then(ColorWhen::parse)
                .unwrap_or_default();
        }
    }
    when
}

/// One policy, evaluated for the stream being written (help/doctor stdout,
/// diagnostics stderr). Empty `NO_COLOR` does not disable color.
pub(crate) fn color_enabled(terminal: bool) -> bool {
    match color_when() {
        ColorWhen::Always => true,
        ColorWhen::Never => false,
        ColorWhen::Auto => color_policy(
            terminal,
            std::env::var_os("NO_COLOR").as_deref(),
            std::env::var_os("TERM").as_deref(),
            std::env::var_os("CLICOLOR_FORCE").as_deref(),
            std::env::var_os("CLICOLOR").as_deref(),
        ),
    }
}

fn color_policy(
    terminal: bool,
    no_color: Option<&std::ffi::OsStr>,
    term: Option<&std::ffi::OsStr>,
    force: Option<&std::ffi::OsStr>,
    clicolor: Option<&std::ffi::OsStr>,
) -> bool {
    if no_color.is_some_and(|v| !v.is_empty()) || term == Some(std::ffi::OsStr::new("dumb")) {
        return false;
    }
    if force.is_some_and(|v| !v.is_empty() && v != "0") {
        return true;
    }
    clicolor != Some(std::ffi::OsStr::new("0")) && terminal
}

/// Only the wordmark and severity carry styling; the actionable payload is plain.
pub(crate) fn human_line(severity: Severity, args: fmt::Arguments<'_>, color: bool) -> String {
    let label = severity.label();
    if color {
        let wordmark = anstyle::Style::new().bold();
        let style = severity.style();
        format!("{wordmark}phux{wordmark:#}: {style}{label}{style:#}: {args}")
    } else {
        format!("phux: {label}: {args}")
    }
}

pub(crate) fn diagnostic(severity: Severity, args: fmt::Arguments<'_>) {
    // A refusal carries its remedies as trailing `hint: ` lines
    // (`phux_config::production::split_hints`); they print as hints.
    let text = phux_protocol::text::plain_message(&args.to_string());
    let (message, hints) = phux_config::production::split_hints(&text);
    // Under `--json` the line waits to learn whether it is a failure.
    if machine::holding() && machine::hold(severity, message, &hints) {
        return;
    }
    print_diagnostic(severity, message, &hints);
}

/// Print one diagnostic and its remedies now.
fn print_diagnostic(severity: Severity, message: &str, hints: &[impl AsRef<str>]) {
    use std::io::IsTerminal as _;
    // Held lines printed after a `--json` success stay unstyled.
    let color = !machine::holding() && color_enabled(io::stderr().is_terminal());
    let line = human_line(severity, format_args!("{message}"), color);
    // A `switch-host` successor that has not attached yet is still on the
    // previous process's alt screen; the message belongs on the shell's.
    phux_tui::attach::leave_inherited_alt_screen();
    let _ = writeln!(io::stderr().lock(), "{line}");
    for remedy in hints {
        print_hint(remedy.as_ref());
    }
}

/// Remedies may span lines, but every line is an unstyled hint. A line
/// that already carries the `hint: ` marker is not marked twice.
pub(crate) fn hint(args: fmt::Arguments<'_>) {
    let text = phux_protocol::text::plain_message(&args.to_string());
    if machine::holding() && machine::hold_hint(&text) {
        return;
    }
    print_hint(&text);
}

fn print_hint(text: &str) {
    phux_tui::attach::leave_inherited_alt_screen();
    let mut stderr = io::stderr().lock();
    for line in text.lines() {
        let line = line.trim_start();
        let line = line
            .strip_prefix(phux_config::production::HINT_PREFIX)
            .unwrap_or(line);
        let _ = writeln!(stderr, "  hint: {line}");
    }
}

macro_rules! error {
    ($($arg:tt)*) => { $crate::output::diagnostic($crate::output::Severity::Error, ::core::format_args!($($arg)*)) };
}
macro_rules! warn {
    ($($arg:tt)*) => { $crate::output::diagnostic($crate::output::Severity::Warn, ::core::format_args!($($arg)*)) };
}
macro_rules! info {
    ($($arg:tt)*) => { $crate::output::diagnostic($crate::output::Severity::Info, ::core::format_args!($($arg)*)) };
}
macro_rules! ok {
    ($($arg:tt)*) => { $crate::output::diagnostic($crate::output::Severity::Ok, ::core::format_args!($($arg)*)) };
}
macro_rules! hint {
    ($($arg:tt)*) => { $crate::output::hint(::core::format_args!($($arg)*)) };
}

/// Existing multi-line diagnostics have one failure followed by remedies.
/// The producers return payloads, not prefixed/rendered lines.
pub(crate) fn error_block<'a>(lines: impl IntoIterator<Item = &'a str>) {
    let mut lines = lines.into_iter();
    if let Some(message) = lines.next() {
        diagnostic(Severity::Error, format_args!("{message}"));
    }
    for remedy in lines {
        hint(format_args!("{remedy}"));
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorWhen, Severity, color_policy, color_when_in, human_line};
    use std::ffi::OsStr;

    #[test]
    fn a_created_id_is_bare_on_a_pipe_and_a_sentence_on_a_terminal() {
        let sentence =
            |terminal| super::created_stdout(terminal, "@7", format_args!("Created pane @7."));
        assert_eq!(sentence(false), "@7");
        assert_eq!(sentence(true), "Created pane @7.");
    }

    #[test]
    fn color_flag_is_read_from_argv_last_one_wins() {
        let when = |args: &[&str]| color_when_in(args.iter().copied());
        assert_eq!(when(&[]), ColorWhen::Auto);
        assert_eq!(when(&["--color=always", "doctor"]), ColorWhen::Always);
        assert_eq!(when(&["ls", "--color", "never"]), ColorWhen::Never);
        assert_eq!(
            when(&["--color=never", "--color=always"]),
            ColorWhen::Always
        );
        assert_eq!(when(&["--color=bogus"]), ColorWhen::Auto);
        // After `--` the words belong to another program.
        assert_eq!(
            when(&["run", "--", "ls", "--color=always"]),
            ColorWhen::Auto
        );
    }

    #[test]
    fn color_policy_respects_precedence_and_stream_terminal() {
        let os = |s| Some(OsStr::new(s));
        assert!(!color_policy(false, None, None, None, None));
        assert!(color_policy(true, None, None, None, None));
        assert!(!color_policy(true, os("1"), None, os("1"), None));
        assert!(!color_policy(true, None, os("dumb"), os("1"), None));
        assert!(color_policy(false, os(""), None, os("1"), os("0")));
        assert!(!color_policy(true, None, None, os("0"), os("0")));
        assert!(!color_policy(false, None, None, os(""), None));
        assert!(!color_policy(true, None, None, None, os("0")));
    }

    #[test]
    fn human_line_styles_only_wordmark_and_label() {
        for (severity, label, color) in [
            (Severity::Error, "error", 31),
            (Severity::Warn, "warn", 33),
            (Severity::Info, "info", 36),
            (Severity::Ok, "ok", 32),
        ] {
            assert_eq!(
                human_line(severity, format_args!("message"), false),
                format!("phux: {label}: message")
            );
            assert_eq!(
                human_line(severity, format_args!("message"), true),
                format!("\x1b[1mphux\x1b[0m: \x1b[{color}m{label}\x1b[0m: message")
            );
        }
    }
}
