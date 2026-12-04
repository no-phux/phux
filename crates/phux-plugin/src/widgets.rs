//! Plugin `[[widgets]]` and `exec` status widgets: the half every client
//! shares.
//!
//! Which contributions a client gets, how often an `exec` command runs, how
//! long it may take, how much of its output is read, what a failed run
//! leaves on screen, and how its escape sequences are read.
//!
//! An `exec` command is always a child process with `kill_on_drop` set, run
//! by the client with no plugin variables, from the client's working
//! directory. A run reads stdout's first line (at most [`MAX_LINE_BYTES`])
//! and drains the rest; stderr is discarded. A run that fails to start or
//! times out keeps the last good output; a non-zero exit still shows what
//! it printed, as status-line scripts expect.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use phux_config::WidgetSpec;
use phux_config::loader as config_loader;
use phux_config::plugin::{self, PluginManifest, PluginWidgetSlot};
use phux_config::widget::kinds::{exec, text};
use phux_config::widget::{CellStyle, split_universal, validate};
use tokio::io::AsyncReadExt as _;
use tokio::process::Command;

use crate::PluginActionError;

/// The bar repaints once a second, so a faster cadence is never visible.
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);

/// Hard ceiling on one run's wall clock. A run is otherwise bounded by its
/// own interval (so runs never pile up), but a widget on a long interval
/// (say `5m`) should not hold a wedged child for five minutes.
pub const MAX_RUN_TIMEOUT: Duration = Duration::from_secs(10);

/// The most of stdout's first line a run keeps, in bytes. The rest of the
/// output is read and dropped, so a chatty command cannot grow a client.
pub const MAX_LINE_BYTES: usize = 4096;

/// One `exec` widget's command and cadence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecCommand {
    /// Command argv; a TOML string command resolves to `/bin/sh -c`.
    pub argv: Vec<String>,
    /// Run cadence, floored to [`MIN_INTERVAL`].
    pub interval: Duration,
}

impl ExecCommand {
    /// `argv` every `interval`, floored to [`MIN_INTERVAL`].
    #[must_use]
    pub fn new(argv: Vec<String>, interval: Duration) -> Self {
        Self {
            argv,
            interval: interval.max(MIN_INTERVAL),
        }
    }

    /// One run's deadline: its interval, at most [`MAX_RUN_TIMEOUT`].
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.interval.min(MAX_RUN_TIMEOUT)
    }
}

/// Run `command` once. `Some(line)` is stdout's first line, raw (escapes
/// included, without its line ending), to show; `None` keeps the last
/// output: the command failed to start or timed out.
pub async fn run_once(command: &ExecCommand) -> Option<String> {
    match first_line(&command.argv, command.timeout()).await {
        Ok(Some((line, status))) => {
            if status != Some(0) {
                tracing::debug!(
                    argv = ?command.argv,
                    exit_code = ?status,
                    "exec widget command exited non-zero",
                );
            }
            Some(line)
        }
        Ok(None) => {
            tracing::warn!(
                argv = ?command.argv,
                "exec widget command timed out; keeping last output",
            );
            None
        }
        Err(err) => {
            tracing::warn!(
                argv = ?command.argv,
                error = %err,
                "exec widget command failed to run; keeping last output",
            );
            None
        }
    }
}

/// Drive `command` forever, handing each shown line to `apply`.
///
/// It runs at once (so the bar fills without waiting an interval), then on
/// every tick. A slow run pushes the next one out rather than bursting to
/// catch up.
pub async fn drive(command: ExecCommand, mut apply: impl FnMut(String)) {
    let mut tick = tokio::time::interval(command.interval);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if let Some(line) = run_once(&command).await {
            apply(line);
        }
    }
}

/// `Ok(None)` on timeout, else the first line and the exit code.
async fn first_line(
    argv: &[String],
    timeout: Duration,
) -> std::io::Result<Option<(String, Option<i32>)>> {
    let Some((program, rest)) = argv.split_first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "exec widget argv is empty",
        ));
    };
    let mut child = Command::new(program)
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take();
    let run = async move {
        let line = match stdout {
            Some(stdout) => read_first_line(stdout).await?,
            None => Vec::new(),
        };
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((line, status.code()))
    };
    match tokio::time::timeout(timeout, run).await {
        Ok(result) => {
            let (line, code) = result?;
            Ok(Some((String::from_utf8_lossy(&line).into_owned(), code)))
        }
        Err(_) => Ok(None),
    }
}

/// The first line of `out`, at most [`MAX_LINE_BYTES`], without its line
/// ending; everything after it is read and dropped.
async fn read_first_line(mut out: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut full = false;
    let mut buf = [0u8; 4096];
    loop {
        let n = out.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if full {
            continue;
        }
        let chunk = &buf[..n];
        let end = chunk.iter().position(|b| *b == b'\n');
        line.extend_from_slice(&chunk[..end.unwrap_or(n)]);
        full = end.is_some() || line.len() >= MAX_LINE_BYTES;
    }
    line.truncate(MAX_LINE_BYTES);
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(line)
}

/// Runs `exec` commands for an embedder with no async runtime of its own,
/// on one thread. Dropping it stops every command and kills any child
/// still running.
#[derive(Debug)]
pub struct Runner {
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Runner {
    /// Drive each of `commands` (see [`drive`]) on a thread of its own,
    /// handing `on_line(index, line)` each line to show.
    ///
    /// # Errors
    ///
    /// When the thread or its runtime cannot start.
    pub fn spawn(
        commands: Vec<ExecCommand>,
        on_line: impl Fn(usize, String) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let on_line = std::sync::Arc::new(on_line);
        std::thread::Builder::new()
            .name("phux-plugin-widgets".into())
            .spawn(move || {
                runtime.block_on(async move {
                    for (index, command) in commands.into_iter().enumerate() {
                        let on_line = on_line.clone();
                        tokio::spawn(drive(command, move |line| on_line(index, line)));
                    }
                    // The sender's drop is the stop.
                    let _ = stopped.await;
                });
                // Dropping the runtime cancels every task; `kill_on_drop`
                // takes their children down with them.
            })?;
        Ok(Self { _stop: stop })
    }
}

/// What a plugin widget draws, as a client without a terminal's cell grid
/// reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetKind {
    /// `exec`: the first line of a command, on an interval.
    Exec {
        /// The command and its cadence.
        command: ExecCommand,
        /// Interpret SGR escapes into cell styles, or strip them.
        parse_ansi: bool,
    },
    /// `text`: a literal string.
    Text(String),
    /// Any other built-in kind, which reads a terminal client's own state.
    Other(String),
}

/// One `[[widgets]]` contribution from an enabled plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredWidget {
    /// Manifest id of the plugin.
    pub plugin: String,
    /// Plugin-local widget id.
    pub id: String,
    /// The status-bar slot it appends to.
    pub slot: PluginWidgetSlot,
    /// What it draws.
    pub kind: WidgetKind,
}

/// Every valid `[[widgets]]` contribution of `manifests`, in order.
///
/// One that fails validation is dropped with a warning, exactly as the
/// terminal's status bar drops it, so one broken plugin cannot break the
/// bar.
#[must_use]
pub fn widgets_from_manifests(manifests: &[PluginManifest]) -> Vec<ConfiguredWidget> {
    let mut widgets = Vec::new();
    for manifest in manifests {
        for widget in &manifest.widgets {
            let spec = WidgetSpec {
                kind: widget.kind.clone(),
                opts: widget.opts.clone(),
            };
            match kind_of(&spec) {
                Ok(kind) => widgets.push(ConfiguredWidget {
                    plugin: manifest.id.clone(),
                    id: widget.id.clone(),
                    slot: widget.slot,
                    kind,
                }),
                Err(err) => tracing::warn!(
                    plugin = %manifest.id,
                    widget = %widget.id,
                    error = %err,
                    "dropping plugin status-widget contribution that failed validation",
                ),
            }
        }
    }
    widgets
}

fn kind_of(spec: &WidgetSpec) -> Result<WidgetKind, phux_config::widget::WidgetError> {
    validate(spec)?;
    let (_, opts) = split_universal(spec)?;
    Ok(match spec.kind.as_str() {
        "exec" => {
            let opts = exec::parse(&opts)?;
            WidgetKind::Exec {
                command: ExecCommand::new(opts.argv, opts.interval),
                parse_ansi: opts.parse_ansi,
            }
        }
        "text" => WidgetKind::Text(text::parse(&opts)?.value),
        other => WidgetKind::Other(other.to_owned()),
    })
}

/// A client's plugin surfaces: sidebar sections and status widgets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfiguredSurfaces {
    /// `[[sidebar]]` sections, at most [`crate::sidebar::MAX_SECTIONS`].
    pub sidebar: Vec<crate::sidebar::SectionSpec>,
    /// `[[widgets]]` contributions.
    pub widgets: Vec<ConfiguredWidget>,
}

/// The sidebar sections and widgets of the local configuration's enabled
/// plugins.
///
/// # Errors
///
/// When the config can't be loaded; a broken manifest is skipped.
pub fn configured_surfaces(config_path: &Path) -> Result<ConfiguredSurfaces, PluginActionError> {
    let cfg = config_loader::load_from(config_path)?;
    let manifests = plugin::load_enabled_manifests(config_path, &cfg.plugins);
    let manifests: Vec<PluginManifest> = manifests
        .into_iter()
        .filter(|manifest| plugin::platforms_allow(manifest.platforms.as_deref()))
        .collect();
    Ok(ConfiguredSurfaces {
        sidebar: crate::sidebar::specs_from_manifests(&manifests),
        widgets: widgets_from_manifests(&manifests),
    })
}

/// One character of an output line and its SGR style; `None` is plain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledChar {
    /// The character.
    pub ch: char,
    /// Its style, when SGR set one.
    pub style: Option<CellStyle>,
}

/// Interpret one output line: SGR sequences set the running style; every
/// other escape sequence and control character is dropped.
#[must_use]
pub fn parse_ansi_line(line: &str) -> Vec<StyledChar> {
    let mut out = Vec::new();
    let mut style = CellStyle::default();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ESC {
            consume_escape(&mut chars, &mut style);
            continue;
        }
        if c.is_control() {
            continue;
        }
        out.push(StyledChar {
            ch: c,
            style: (!style.is_plain()).then(|| style.clone()),
        });
    }
    out
}

/// One output line with every escape sequence and control character
/// dropped, uninterpreted.
#[must_use]
pub fn strip_escapes(line: &str) -> String {
    parse_ansi_line(line).into_iter().map(|c| c.ch).collect()
}

/// The most characters [`plain_text`] keeps.
pub const MAX_TEXT_CHARS: usize = 256;

/// A widget's words for a client that draws text in its own ink: escape
/// sequences and control characters dropped, trimmed, at most
/// [`MAX_TEXT_CHARS`].
#[must_use]
pub fn plain_text(line: &str) -> String {
    strip_escapes(line)
        .trim()
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect()
}

const ESC: char = '\u{1b}';
const BEL: char = '\u{7}';

type LineChars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// Consume the escape sequence that follows an ESC: an SGR sequence folds
/// into `style`; anything else is discarded.
fn consume_escape(chars: &mut LineChars<'_>, style: &mut CellStyle) {
    match chars.peek() {
        Some('[') => {
            chars.next();
            if let Some(params) = read_csi_sgr_params(chars) {
                apply_sgr(style, &params);
            }
        }
        Some(']') => {
            chars.next();
            skip_osc(chars);
        }
        _ => skip_short_escape(chars),
    }
}

/// Read a CSI's parameters through its final byte, returning them only when
/// that final byte is `m` (SGR). An unterminated CSI yields `None`.
fn read_csi_sgr_params(chars: &mut LineChars<'_>) -> Option<String> {
    let mut params = String::new();
    for n in chars.by_ref() {
        if is_csi_final_byte(n) {
            return (n == 'm').then_some(params);
        }
        params.push(n);
    }
    None
}

fn is_csi_final_byte(c: char) -> bool {
    ('\u{40}'..='\u{7e}').contains(&c)
}

/// Skip an OSC body through its terminator: BEL or ST (ESC `\`).
fn skip_osc(chars: &mut LineChars<'_>) {
    while let Some(n) = chars.next() {
        if n == BEL {
            return;
        }
        if n == ESC && chars.peek() == Some(&'\\') {
            chars.next();
            return;
        }
    }
}

/// Skip a two-char escape; charset designations carry one more char.
fn skip_short_escape(chars: &mut LineChars<'_>) {
    if let Some(n) = chars.next()
        && matches!(n, '(' | ')' | '*' | '+')
    {
        chars.next();
    }
}

/// Fold one SGR parameter list into a running [`CellStyle`], ignoring
/// unknown parameters.
fn apply_sgr(style: &mut CellStyle, params: &str) {
    let mut iter = params.split(';').map(|p| {
        if p.is_empty() {
            Ok(0)
        } else {
            p.parse::<u16>()
        }
    });
    while let Some(param) = iter.next() {
        let Ok(param) = param else { return };
        match param {
            0 => *style = CellStyle::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.reverse = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.reverse = false,
            30..=37 => style.fg = Some((param - 30).to_string()),
            38 | 48 => {
                let Some(color) = extended_color(&mut iter) else {
                    return;
                };
                if param == 38 {
                    style.fg = Some(color);
                } else {
                    style.bg = Some(color);
                }
            }
            39 => style.fg = None,
            40..=47 => style.bg = Some((param - 40).to_string()),
            49 => style.bg = None,
            90..=97 => style.fg = Some((param - 90 + 8).to_string()),
            100..=107 => style.bg = Some((param - 100 + 8).to_string()),
            _ => {}
        }
    }
}

/// Consume an extended-color payload after `38` / `48`: `5;n` (256-color
/// index) or `2;r;g;b` (`#rrggbb`). `None` aborts the whole sequence.
fn extended_color<I>(iter: &mut I) -> Option<String>
where
    I: Iterator<Item = Result<u16, std::num::ParseIntError>>,
{
    match iter.next()?.ok()? {
        5 => {
            let n = iter.next()?.ok()?;
            (n <= 255).then(|| n.to_string())
        }
        2 => {
            let r = iter.next()?.ok()?;
            let g = iter.next()?.ok()?;
            let b = iter.next()?.ok()?;
            (r <= 255 && g <= 255 && b <= 255).then(|| format!("#{r:02x}{g:02x}{b:02x}"))
        }
        _ => None,
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
