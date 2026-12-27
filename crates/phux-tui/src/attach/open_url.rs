//! A pane asks to open a link on this machine (`docs/ssh.md#opening-links`):
//! the prompt, and the answers the driver sends.
//!
//! The prompt is always shown, one at a time, and declining is the default.
//! Opening takes `o`, and only after [`QUIET`] with the prompt on screen and
//! no key pressed, so what was being typed into the pane never opens
//! anything.

use std::cell::{Cell, RefCell};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use phux_client::local_forward::LoopbackLink;
use phux_config::open_url::WebLink;
use phux_protocol::ResourceId;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::open_url::OPEN_URL_SECS;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::render::overlay::widgets::{Modal, centered_panel, modal_inner_width, wrap_words};
use crate::render::overlay::{OverlayCommand, RenderOverlay};
use crate::render::{ChromeBreakpoints, Theme};

/// How long the prompt must be on screen with no key pressed before a key
/// can answer it.
const QUIET: Duration = Duration::from_secs(1);
/// When the server takes the silence as a decline.
const DEADLINE: Duration = Duration::from_secs(OPEN_URL_SECS);
/// After a decline, how long further requests are declined unasked.
const COOLDOWN: Duration = Duration::from_secs(3);
/// How long a link's `phux forward` has to start listening.
const FORWARD_START: Duration = Duration::from_secs(5);

/// Whether a link opened here reaches the person: not on the far side of an
/// ssh login or in another server's pane, and on a desktop.
pub(in crate::attach) fn opens_here() -> bool {
    let set = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    let elsewhere = ["SSH_CONNECTION", "SSH_TTY", "PHUX_TERMINAL_ID"];
    let desktop = cfg!(target_os = "macos") || set("DISPLAY") || set("WAYLAND_DISPLAY");
    desktop && !elsewhere.into_iter().any(set)
}

/// Hand `link` to the system's opener, as its one argument.
pub(in crate::attach) fn open(link: &WebLink) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener)
        .arg(link.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reaped on a thread, so it leaves no zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// What to open for `link` once `forward` listens: a link to a loopback
/// port as the forward serves it (a wildcard or other loopback address
/// opens as `localhost` or `127.0.0.1`). A sign-in's own link is opened as
/// it is.
pub(in crate::attach) fn forwarded_link(link: WebLink, forward: Option<&Forward>) -> WebLink {
    forward
        .and_then(|forward| {
            let opened = LoopbackLink::parse(link.as_str())?.opened_at(forward.port);
            WebLink::parse(&opened).ok()
        })
        .unwrap_or(link)
}

/// One answer for the server: the link to open, or `None` to decline.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::attach) struct Answer {
    pub(in crate::attach) terminal: ResourceId,
    pub(in crate::attach) id: u64,
    pub(in crate::attach) link: Option<WebLink>,
    /// The port to forward before opening it.
    pub(in crate::attach) forward: Option<Forward>,
}

/// A loopback port on the server's machine, reached here on the same port
/// with `phux forward -L PORT --remote REMOTE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::attach) struct Forward {
    port: u16,
    remote: String,
}

/// The `phux forward` runs this client started for links, kept across
/// session switches and reconnects. Each serves its port until this process
/// ends, however it ends: its watcher holds the read end of a pipe only this
/// process writes, and stops the forward when it closes.
static LINK_FORWARDS: Mutex<Vec<(Forward, Child, ChildStdout)>> = Mutex::new(Vec::new());

/// Starts `phux forward` ($0) for port $1 from remote $2. Its stdout is the
/// caller's pipe, which reports it listening and closes when it ends; a
/// watcher stops it when the caller's end of stdin closes. The watcher reads
/// that as 3: dash gives a background job /dev/null for its stdin, even with
/// `<&0`, and would stop the forward at once.
const FORWARD_SCRIPT: &str = r#"exec 3<&0
"$0" forward -L "$1" --remote "$2" </dev/null 3<&- & f=$!
exec >/dev/null
{ cat <&3; kill "$f"; } 2>/dev/null &
exec 3<&-
wait "$f""#;

fn link_forwards() -> std::sync::MutexGuard<'static, Vec<(Forward, Child, ChildStdout)>> {
    LINK_FORWARDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Start `forward` unless one this client started still runs. False when it
/// did not start listening within [`FORWARD_START`]: the port is taken here,
/// the machine policy or the server refused, or it never connected.
pub(in crate::attach) async fn ensure_forward(forward: &Forward) -> bool {
    {
        let mut running = link_forwards();
        running.retain_mut(|(_, child, _)| matches!(child.try_wait(), Ok(None)));
        if running.iter().any(|(started, ..)| started == forward) {
            return true;
        }
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| "phux".into());
    let spawned = Command::new("/bin/sh")
        .arg("-c")
        .arg(FORWARD_SCRIPT)
        .arg(exe)
        .arg(forward.port.to_string())
        .arg(&forward.remote)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!(%err, "could not start phux forward for a link");
            return false;
        }
    };
    let Some(stdout) = child.stdout.take() else {
        return false;
    };
    // `phux forward` prints its first line once it listens, and nothing
    // when it fails. The pipe is kept open so it never writes to a closed
    // one.
    let ready = tokio::task::spawn_blocking(move || {
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        let read = std::io::BufRead::read_line(&mut reader, &mut line);
        (matches!(read, Ok(n) if n > 0), reader.into_inner())
    });
    // ponytail: the attach loop waits here (well under a second once
    // connected, FORWARD_START at most); move it to a task if that
    // stall shows.
    if let Ok(Ok((true, stdout))) = tokio::time::timeout(FORWARD_START, ready).await {
        link_forwards().push((forward.clone(), child, stdout));
        return true;
    }
    tracing::warn!(port = forward.port, "phux forward for a link did not start");
    // Dropping its stdin stops the forward; killing the shell ends a read
    // still waiting on its pipe.
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// The requests the driver and the prompt share.
#[derive(Debug, Default)]
pub(in crate::attach) struct OpenUrls {
    /// When the prompt on screen expires.
    expires: Option<Instant>,
    /// When a prompt was last declined.
    declined: Option<Instant>,
    /// Answers not sent yet.
    answers: Vec<Answer>,
}

pub(in crate::attach) type SharedOpenUrls = Rc<RefCell<OpenUrls>>;

impl OpenUrls {
    /// When the prompt on screen must go.
    pub(in crate::attach) const fn deadline(&self) -> Option<Instant> {
        self.expires
    }

    pub(in crate::attach) fn take_answers(&mut self) -> Vec<Answer> {
        std::mem::take(&mut self.answers)
    }

    /// The link to ask about. A bad one, and any while another is up or was
    /// just declined, is declined here.
    pub(in crate::attach) fn on_request(
        &mut self,
        terminal: &ResourceId,
        id: u64,
        url: &str,
        now: Instant,
    ) -> Option<WebLink> {
        let busy = self.expires.is_some_and(|at| now < at)
            || (self.declined).is_some_and(|at| now.duration_since(at) < COOLDOWN);
        let link = WebLink::parse(url).ok().filter(|_| !busy);
        if link.is_some() {
            self.expires = Some(now + DEADLINE);
        } else {
            self.decline(terminal, id);
        }
        link
    }

    /// Decline a request unasked.
    pub(in crate::attach) fn decline(&mut self, terminal: &ResourceId, id: u64) {
        self.answers.push(Answer {
            terminal: terminal.clone(),
            id,
            link: None,
            forward: None,
        });
    }
}

/// The prompt. Dropped unanswered, it declines.
pub(in crate::attach) struct OpenUrlOverlay {
    terminal: ResourceId,
    id: u64,
    link: WebLink,
    who: String,
    note: Option<[String; 2]>,
    forward: Option<Forward>,
    urls: SharedOpenUrls,
    expires: Instant,
    answered: bool,
    /// Since when it has been on screen with no key pressed.
    quiet: Cell<Option<Instant>>,
    /// The site's name fits on screen.
    legible: Cell<bool>,
    /// First row shown, and the rows the last paint had room for.
    top: usize,
    rows: Cell<(usize, usize)>,
    theme: Theme,
    breakpoints: ChromeBreakpoints,
}

impl OpenUrlOverlay {
    /// Ask about `link` from `terminal`. `host` names the server's machine
    /// and `remote` is its name in `--remote`, when it has one.
    pub(in crate::attach) fn new(
        (terminal, id, link): (ResourceId, u64, WebLink),
        (host, session, remote): (&str, &str, Option<&str>),
        urls: SharedOpenUrls,
        now: Instant,
        theme: &Theme,
    ) -> Self {
        let pane = crate::attach::server_frame::pane_label(&terminal);
        let who = plain(&format!(
            "{pane} in {session} on {host} asks to open this link here:"
        ));
        // A linked machine's pane is beyond the server, out of a forward's
        // reach.
        let remote = remote.filter(|_| terminal.host().is_none());
        let refused = || {
            phux_config::machine_policy::MachinePolicy::read()
                .refusal(phux_config::machine_policy::Feature::Forwarding)
        };
        let (note, forward) = remote
            .and_then(|remote| forward_note(&link, remote, refused()))
            .unzip();
        Self {
            terminal,
            id,
            link,
            who,
            note,
            forward: forward.flatten(),
            urls,
            expires: now + DEADLINE,
            answered: false,
            quiet: Cell::new(None),
            legible: Cell::new(false),
            top: 0,
            rows: Cell::new((0, 0)),
            theme: *theme,
            breakpoints: ChromeBreakpoints::default(),
        }
    }

    /// Every row at `width`, and how many of them, from the top, name who
    /// asks and the site.
    fn lines(&self, width: u16) -> (Vec<Line<'static>>, usize) {
        let width = usize::from(width).max(1);
        let text = Style::default().fg(self.theme.text);
        let who = wrap_words(&self.who, width);
        let site = chunks(self.link.host(), width);
        let named = who.len() + site.len();
        let note = self.note.iter().flat_map(|note| {
            let rows = note.iter().flat_map(|line| wrap_words(line, width));
            std::iter::once(String::new()).chain(rows)
        });
        let styled = |style| move |row: String| Line::from(Span::styled(row, style));
        let lines = (who.into_iter().map(styled(text)))
            .chain(
                site.into_iter()
                    .map(styled(text.add_modifier(Modifier::BOLD))),
            )
            .chain([Line::default()])
            .chain(
                chunks(self.link.as_str(), width)
                    .into_iter()
                    .map(styled(text)),
            )
            .chain(note.map(styled(Style::default().fg(self.theme.dim))))
            .collect();
        (lines, named)
    }

    fn area(&self, outer: Rect) -> Rect {
        let panel = centered_panel(outer, 7, 40, 6, self.breakpoints);
        let (lines, _) = self.lines(modal_inner_width(panel.width));
        let height = u16::try_from(lines.len() + 2)
            .unwrap_or(u16::MAX)
            .min(outer.height);
        let y = outer.y + (outer.height - height) / 2;
        Rect { y, height, ..panel }
    }

    fn answer(&mut self, open: bool, now: Instant) -> OverlayCommand {
        let open = open && now < self.expires;
        self.settle(open.then(|| (self.link.clone(), self.forward.clone())), now);
        OverlayCommand::Dismiss
    }

    fn settle(&mut self, open: Option<(WebLink, Option<Forward>)>, now: Instant) {
        if std::mem::replace(&mut self.answered, true) {
            return;
        }
        let mut urls = self.urls.borrow_mut();
        urls.expires = None;
        if open.is_none() {
            urls.declined = Some(now);
        }
        let (link, forward) = open.unzip();
        urls.answers.push(Answer {
            terminal: self.terminal.clone(),
            id: self.id,
            link,
            forward: forward.flatten(),
        });
    }

    fn key_at(&mut self, key: &KeyEvent, now: Instant) -> OverlayCommand {
        if key.action == KeyAction::Release {
            return OverlayCommand::Stay;
        }
        let chord = ModSet::SHIFT | ModSet::CTRL | ModSet::ALT | ModSet::SUPER;
        let bare = !key.mods.intersects(chord) && key.action == KeyAction::Press;
        if bare && key.key == PhysicalKey::Escape {
            return self.answer(false, now);
        }
        // Any key starts the quiet again, so a person typing never gets there.
        let armed = self
            .quiet
            .get()
            .is_some_and(|at| now.duration_since(at) >= QUIET);
        self.quiet.set(self.quiet.get().map(|_| now));
        let (total, room) = self.rows.get();
        let last = total.saturating_sub(room);
        match key.key {
            PhysicalKey::ArrowDown => self.top = (self.top + 1).min(last),
            PhysicalKey::ArrowUp => self.top = self.top.saturating_sub(1),
            PhysicalKey::PageDown => self.top = (self.top + room).min(last),
            PhysicalKey::PageUp => self.top = self.top.saturating_sub(room),
            PhysicalKey::O if bare && armed && self.legible.get() => {
                return self.answer(true, now);
            }
            PhysicalKey::N | PhysicalKey::Enter if bare && armed => {
                return self.answer(false, now);
            }
            _ => {}
        }
        OverlayCommand::Stay
    }
}

impl Drop for OpenUrlOverlay {
    fn drop(&mut self) {
        self.settle(None, Instant::now());
    }
}

impl RenderOverlay for OpenUrlOverlay {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        let area = self.area(area);
        let (lines, named) = self.lines(modal_inner_width(area.width));
        let total = lines.len();
        let room = usize::from(area.height.saturating_sub(2));
        let top = self.top.min(total.saturating_sub(room));
        self.rows.set((total, room));
        self.legible.set(named < room);
        self.quiet
            .set(self.quiet.get().or_else(|| Some(Instant::now())));
        let status = if total > room {
            format!("{}-{} of {total}", top + 1, (top + room).min(total))
        } else {
            String::new()
        };
        let shown = lines.into_iter().skip(top).take(room).collect();
        Modal::new(&self.theme, "Open a link?", shown)
            .footer(status, "↑↓ scroll · o open · esc decline")
            .render_into(area, buf);
    }

    fn bounds(&self, area: Rect) -> Option<Rect> {
        Some(self.area(area))
    }

    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.breakpoints = bp;
    }

    fn set_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
    }

    fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }

    fn asks(&self) -> bool {
        true
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        self.key_at(key, Instant::now())
    }

    fn handle_paste(&mut self, _text: &str) {
        self.quiet.set(self.quiet.get().map(|_| Instant::now()));
    }
}

/// What reaching `link` from here takes when it names a port on this
/// machine, which another machine's pane means as its own: opening it
/// forwards that port from `remote` first, unless this machine's policy
/// turns forwarding off (`refused`).
fn forward_note(
    link: &WebLink,
    remote: &str,
    refused: Option<String>,
) -> Option<([String; 2], Option<Forward>)> {
    let (port, why) = if let Some(back) = LoopbackLink::callback_in(link.as_str()) {
        (back.port(), "It comes back to port")
    } else {
        (LoopbackLink::parse(link.as_str())?.port(), "It opens port")
    };
    let (then, forward) = refused.map_or_else(
        || {
            (
                format!("Opening it forwards that port from {remote} first."),
                Some(Forward {
                    port,
                    remote: remote.to_owned(),
                }),
            )
        },
        |refusal| (format!("Not forwarded: {refusal}"), None),
    );
    let lines = [format!("{why} {port} on this machine."), then];
    Some((lines.map(|line| plain(&line)), forward))
}

/// `text` without what could hide or reorder it: names come from the server.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || c.is_ascii_graphic() || *c == ' ')
        .collect()
}

/// ASCII `text` cut every `width` columns.
fn chunks(text: &str, width: usize) -> Vec<String> {
    text.as_bytes()
        .chunks(width)
        .map(|row| String::from_utf8_lossy(row).into_owned())
        .collect()
}

#[cfg(test)]
mod tests;
