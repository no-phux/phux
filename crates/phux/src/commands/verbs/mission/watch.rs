//! `phux mission --watch`: the board, drawn again whenever it is another.

use std::io::{IsTerminal as _, Write as _};
use std::process::ExitCode;
use std::time::Duration;

use phux_protocol::v2 as wire;

use super::super::{Done, EXIT_FAILURE, Refusal, Server, codes};
use super::show::{boards, document, text};

/// Ages on the board, and blocks of other sessions, are looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Many changes at once are one new board.
const SETTLE: Duration = Duration::from_millis(100);

/// Show it again whenever it is another. A server that is replaced meanwhile
/// is asked again.
pub(super) async fn follow(mut server: Server, only: Option<wire::SessionKey>) -> Done {
    let is_screen = !server.json && std::io::stdout().is_terminal();
    let _hidden = is_screen.then(NoCursor::new);
    let mut last = String::new();
    loop {
        let boards = match boards(&mut server, only).await {
            Err(why) if why.err.code == codes::SERVER_DISCONNECTED => {
                server.link = server.next_server().await.ok_or(why)?;
                continue;
            }
            boards => boards?,
        };
        let now = if server.json {
            document(&boards).to_string()
        } else {
            text(&boards).join("\n")
        };
        if now != last {
            draw(&now, is_screen);
            last = now;
        }
        if only.is_some() && boards.is_empty() {
            let message = "the mission has gone with its session";
            return Err(Refusal::new(codes::STREAM_ENDED, message, "", EXIT_FAILURE));
        }
        let news = async {
            // What is lost is found out when the board is read again.
            let _ = server.link.next().await;
            tokio::time::sleep(SETTLE).await;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(ExitCode::SUCCESS),
            () = tokio::time::sleep(LOOK_AGAIN) => {}
            () = news => {}
        }
    }
}

/// No cursor blinks under the board. It is back however this ends.
struct NoCursor;

impl NoCursor {
    fn new() -> Self {
        out!("\x1b[?25l");
        Self
    }
}

impl Drop for NoCursor {
    fn drop(&mut self) {
        out!("\x1b[?25h");
        let _ = std::io::stdout().flush();
    }
}

/// On a screen each board takes the place of the last one.
fn draw(board: &str, is_screen: bool) {
    if !is_screen {
        outln!("{board}");
        return;
    }
    let mut out = String::from("\x1b[H");
    for line in board.lines() {
        out.push_str(line);
        out.push_str("\x1b[K\r\n");
    }
    out.push_str("\x1b[J");
    out!("{out}");
    let _ = std::io::stdout().flush();
}
