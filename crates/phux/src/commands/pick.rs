//! `phux pick`: a chooser for scripts. The list is drawn on the calling
//! terminal, and inside a phux pane the same items are open as a question, so
//! that a client can offer them too: the terminal client as a list that is
//! filtered. The first answer counts, typed here or given there.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use phux_config::socket::default_socket_path;
use phux_protocol::text::{plain_answer, plain_answers};
use phux_protocol::v2::terminal::Asked;
use rustix::termios::{self, LocalModes, OptionalActions};
use tokio::sync::oneshot;

use super::verbs::pick::{self, Ended};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// How long the server has to take the question back.
const TAKEN_BACK_WITHIN: Duration = Duration::from_secs(2);

/// What one chunk of terminal input decided.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    More,
    Picked(String),
    Cancel,
}

/// The line typed so far, against the items it may name.
struct Picker<'a> {
    items: &'a [String],
    line: Vec<u8>,
}

impl Picker<'_> {
    /// Feed one `read` of raw terminal bytes; `echo` gets what to draw.
    fn feed(&mut self, chunk: &[u8], echo: &mut Vec<u8>) -> Step {
        for (at, &byte) in chunk.iter().enumerate() {
            match byte {
                // A lone Escape cancels; one that starts a key sequence (an
                // arrow) arrives with its tail in the same read.
                // ponytail: a sequence split across reads reads as Escape.
                0x1b if at + 1 == chunk.len() => return Step::Cancel,
                0x1b => return Step::More,
                0x03 | 0x04 => return Step::Cancel,
                b'\r' | b'\n' => {
                    let typed = String::from_utf8_lossy(&self.line).into_owned();
                    self.line.clear();
                    if let Some(item) = resolve(self.items, &typed) {
                        echo.extend_from_slice(b"\r\n");
                        return Step::Picked(item.to_owned());
                    }
                    if !typed.trim().is_empty() {
                        echo.extend_from_slice(b"\r\n  no such choice");
                    }
                    echo.extend_from_slice(b"\r\n> ");
                }
                0x7f | 0x08 => {
                    // Drop a whole UTF-8 character, not one byte of it.
                    while let Some(last) = self.line.pop() {
                        if last & 0xc0 != 0x80 {
                            echo.extend_from_slice(b"\x08 \x08");
                            break;
                        }
                    }
                }
                byte if byte >= 0x20 => {
                    self.line.push(byte);
                    echo.push(byte);
                }
                _ => {}
            }
        }
        Step::More
    }
}

/// The item `typed` names: its exact text (what a client's card types), else
/// its 1-based number in the list.
fn resolve<'a>(items: &'a [String], typed: &str) -> Option<&'a str> {
    let typed = &plain_answer(typed);
    items
        .iter()
        .find(|item| plain_answer(item) == *typed)
        .or_else(|| {
            let index: usize = typed.parse().ok()?;
            items.get(index.checked_sub(1)?)
        })
        .map(String::as_str)
}

/// The question that offers `items` to the clients. One that cannot have them
/// all is named otherwise, so that no client shows it in place of the list.
fn question(prompt: &str, items: &[String]) -> Asked {
    let suggestions = plain_answers(items);
    let is_whole = suggestions.len() == items.len();
    let name = if is_whole { "pick" } else { "list" };
    Asked {
        id: format!("{name}-{}", std::process::id()),
        question: prompt.to_owned(),
        suggestions,
        for_program: false,
        link: None,
    }
}

/// The items: the arguments, else stdin's nonblank lines.
fn items_from(args: Vec<String>, stdin: impl BufRead) -> io::Result<Vec<String>> {
    if !args.is_empty() {
        return Ok(args);
    }
    let mut items = Vec::new();
    for line in stdin.lines() {
        let line = line?;
        if !line.trim().is_empty() {
            items.push(line);
        }
    }
    Ok(items)
}

/// What comes from the terminal, or from a client.
enum Heard {
    Typed(Vec<u8>),
    Ended(io::Result<()>),
    Client(Ended),
}

/// Give what is typed to `heard`. It may still read when the choice is made,
/// and ends with the program.
fn read_keys(mut tty: File, heard: &Sender<Heard>) {
    let mut buf = [0u8; 1024];
    loop {
        let next = match tty.read(&mut buf) {
            Ok(0) => Heard::Ended(Ok(())),
            Ok(n) => Heard::Typed(buf[..n].to_vec()),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => Heard::Ended(Err(err)),
        };
        let is_over = matches!(next, Heard::Ended(_));
        if heard.send(next).is_err() || is_over {
            return;
        }
    }
}

/// Take keys and a client's answer until one of them decides.
fn decide(tty: &mut File, items: &[String], heard: &Receiver<Heard>) -> io::Result<Step> {
    let mut picker = Picker {
        items,
        line: Vec::new(),
    };
    loop {
        match heard.recv().map_err(io::Error::other)? {
            Heard::Typed(chunk) => {
                let mut echo = Vec::new();
                let step = picker.feed(&chunk, &mut echo);
                tty.write_all(&echo)?;
                if step != Step::More {
                    return Ok(step);
                }
            }
            Heard::Ended(end) => return end.map(|()| Step::Cancel),
            Heard::Client(Ended::Interrupted) => return Ok(Step::Cancel),
            Heard::Client(Ended::Answered(text)) => {
                if let Some(item) = resolve(items, &text) {
                    tty.write_all(b"\r\n")?;
                    return Ok(Step::Picked(item.to_owned()));
                }
            }
        }
    }
}

/// Draw the list and offer it to the clients of the pane this runs in, if it
/// does, until a choice or a cancel. Then restore the terminal mode and take
/// the question back.
fn pick_on(
    tty: &mut File,
    prompt: &str,
    items: &[String],
    socket: Option<PathBuf>,
) -> io::Result<Step> {
    let saved = termios::tcgetattr(&*tty)?;
    let mut raw = saved.clone();
    // ISIG off: Ctrl-C is a cancel this loop sees, so the question is taken back.
    raw.local_modes
        .remove(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG);
    raw.special_codes[termios::SpecialCodeIndex::VMIN] = 1;
    raw.special_codes[termios::SpecialCodeIndex::VTIME] = 0;
    let keys = tty.try_clone()?;
    termios::tcsetattr(&*tty, OptionalActions::Now, &raw)?;

    // Bracketed paste off, so that a pasted answer arrives as plain text.
    let mut screen = format!("\x1b[?2004l{prompt}\r\n");
    for (n, item) in items.iter().enumerate() {
        let _ = write!(screen, "  {}) {item}\r\n", n + 1);
    }
    screen.push_str("> ");
    let result = tty.write_all(screen.as_bytes()).and_then(|()| {
        let (tell, heard) = mpsc::channel();
        let offer = socket.map(|socket| offer(socket, question(prompt, items), items, &tell));
        std::thread::spawn(move || read_keys(keys, &tell));
        let step = decide(tty, items, &heard);
        if let Some((over, done)) = offer {
            drop(over);
            // A server that hangs is not waited for.
            let _ = done.recv_timeout(TAKEN_BACK_WITHIN);
        }
        step
    });
    let _ = termios::tcsetattr(&*tty, OptionalActions::Now, &saved);
    result
}

/// Ask the clients. Dropping the first of what it gives takes the question
/// back, and the second says when that is done.
fn offer(
    socket: PathBuf,
    asked: Asked,
    items: &[String],
    heard: &Sender<Heard>,
) -> (oneshot::Sender<()>, Receiver<()>) {
    let (over, is_over) = oneshot::channel();
    let (done, is_done) = mpsc::channel();
    let (items, heard) = (items.to_vec(), heard.clone());
    std::thread::spawn(move || {
        let fits = |text: &str| resolve(&items, text).is_some();
        if let Some(ended) = pick::ask(socket, &asked, is_over, fits) {
            let _ = heard.send(Heard::Client(ended));
        }
        let _ = done.send(());
    });
    (over, is_done)
}

/// Run `phux pick` as parsed.
pub(crate) fn run(args: crate::commands::PickArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::PickArgs { prompt, items } = args;
    let items = match items_from(items, io::stdin().lock()) {
        Ok(items) if !items.is_empty() => items,
        Ok(_) => {
            error!("nothing to pick: pass items as arguments or one per line on stdin");
            return ExitCode::from(EXIT_USAGE);
        }
        Err(err) => {
            error!("cannot read items from stdin: {err}");
            return ExitCode::from(EXIT_FAILURE);
        }
    };
    let mut tty = match File::options().read(true).write(true).open("/dev/tty") {
        Ok(tty) => tty,
        Err(err) => {
            error!("phux pick needs a terminal to show the list on: /dev/tty: {err}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let in_pane =
        std::env::var_os(crate::environment::TERMINAL_ID_ENV).is_some_and(|v| !v.is_empty());
    let socket = in_pane.then(|| socket.unwrap_or_else(default_socket_path));
    match pick_on(&mut tty, &prompt, &items, socket) {
        Ok(Step::Picked(item)) => {
            outln!("{item}");
            ExitCode::SUCCESS
        }
        Ok(_) => ExitCode::from(EXIT_FAILURE),
        Err(err) => {
            error!("phux pick: {err}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

#[cfg(test)]
mod tests;
