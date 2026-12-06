//! The threads and processes around the daemon: accepting helpers, reading
//! and writing their sockets, and asking `phux` for panes.

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Sender, channel};

use super::{
    Event,
    budget::{Budget, Permit},
};
use crate::pane::{HELLO, INPUT, RESIZE, parse_hello, read_admitted};

pub(super) fn spawn_acceptor(listener: UnixListener, tx: Sender<Event>, budget: Budget) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            let budget = budget.clone();
            std::thread::spawn(move || serve_pane(stream, &tx, &budget));
        }
    });
}

/// Reads one helper's frames until it goes.
fn serve_pane(mut stream: UnixStream, tx: &Sender<Event>, budget: &Budget) {
    let Some((HELLO, body, _permit)) = pane_frame(&mut stream, tx, budget) else {
        return;
    };
    let Some([pane, terminal, cols, rows]) = parse_hello(&body) else {
        return;
    };
    drop(body);
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let _ = tx.send(Event::Connected {
        pane,
        terminal,
        cols: cols as usize,
        rows: rows as usize,
        stream: clone,
    });
    drop(_permit);
    while let Some((kind, body, permit)) = pane_frame(&mut stream, tx, budget) {
        if let Some(event) = pane_event(pane, kind, body, permit)
            && tx.send(event).is_err()
        {
            break;
        }
    }
    let _ = tx.send(Event::Gone(pane));
}

fn pane_frame(
    stream: &mut UnixStream,
    tx: &Sender<Event>,
    budget: &Budget,
) -> Option<(u8, Vec<u8>, Permit)> {
    let frame = read_admitted(stream, |len| {
        budget.reserve(len).map_err(|notify| {
            if notify {
                let (bytes, batches) = budget.high_water();
                let _ = tx.send(Event::Overloaded(bytes, batches));
            }
            std::io::Error::other("input admission budget exhausted")
        })
    });
    match frame {
        Ok(frame) => Some(frame),
        Err(error) => {
            if error.kind() != std::io::ErrorKind::UnexpectedEof {
                eprintln!("phux-nvim: pane input refused: {error}");
            }
            None
        }
    }
}

fn pane_event(pane: u32, kind: u8, body: Vec<u8>, permit: Permit) -> Option<Event> {
    match kind {
        INPUT => Some(Event::Input(pane, body, permit)),
        RESIZE => {
            let text = String::from_utf8_lossy(&body);
            let mut fields = text.split(' ').filter_map(|n| n.parse().ok());
            Some(Event::Resized(pane, fields.next()?, fields.next()?, permit))
        }
        _ => None,
    }
}

/// One writer per pane, so a stalled terminal stalls only itself.
pub(super) fn spawn_writer(mut stream: UnixStream) -> Sender<Vec<u8>> {
    let (tx, rx) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        for frame in rx {
            if stream.write_all(&frame).is_err() {
                return;
            }
        }
    });
    tx
}

/// `phux spawn` beside `anchor`, and `phux swap-pane` for a window Neovim
/// put before it: spawn only opens right of or below.
pub(super) fn spawn_pane(
    anchor: u32,
    side_by_side: bool,
    before: bool,
    socket: &Path,
    id: u32,
) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = format!("@{anchor}");
    let output = Command::new("phux")
        .args(["spawn", "--json", "--target", &target, "--split"])
        .arg(if side_by_side {
            "vertical"
        } else {
            "horizontal"
        })
        .arg("--")
        .arg(exe)
        .arg("pane")
        .arg(socket)
        .arg(id.to_string())
        .output()
        .map_err(|e| format!("phux spawn: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    if before {
        swap_before(&target, &output.stdout)?;
    }
    Ok(())
}

fn swap_before(anchor: &str, body: &[u8]) -> Result<(), String> {
    let doc: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let new = doc["terminal_id"]
        .as_u64()
        .ok_or_else(|| format!("no terminal_id in {doc}"))?;
    let swapped = Command::new("phux")
        .args(["swap-pane", anchor, &format!("@{new}")])
        .output()
        .map_err(|e| format!("phux swap-pane: {e}"))?;
    if !swapped.status.success() {
        // The window still works; it just sits on the other side.
        eprintln!(
            "phux-nvim: swap-pane: {}",
            String::from_utf8_lossy(&swapped.stderr)
        );
    }
    Ok(())
}
