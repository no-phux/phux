//! Servers that are replaced one after another, as seen by a wait: each says
//! its welcome and hangs up at the first request.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use super::{Said, Tested, phux_command, starts};
use crate::cli::{phux, with};
use crate::server::{Server, until};

/// A door to the server, and how often somebody came.
struct Door {
    path: PathBuf,
    came: Arc<AtomicUsize>,
}

impl Door {
    /// The first `gone` who come find a server that is about to go.
    fn to(server: &Server, gone: usize) -> Result<Self, Box<dyn std::error::Error>> {
        let path = server.home.path().join("door.sock");
        let listener = UnixListener::bind(&path)?;
        let came = Arc::new(AtomicUsize::new(0));
        let (count, socket) = (Arc::clone(&came), server.socket());
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let hangs_up = count.fetch_add(1, Ordering::SeqCst) < gone;
                if let Ok(server) = UnixStream::connect(&socket) {
                    joins(&client, &server, hangs_up);
                }
            }
        });
        Ok(Self { path, came })
    }
}

/// What one says goes to the other, until the client asks for something.
fn joins(client: &UnixStream, server: &UnixStream, hangs_up: bool) {
    let welcomed = Arc::new(AtomicBool::new(false));
    for (from, to, is_client) in [(client, server, true), (server, client, false)] {
        let (Ok(mut from), Ok(mut to)) = (from.try_clone(), to.try_clone()) else {
            return;
        };
        let welcomed = Arc::clone(&welcomed);
        thread::spawn(move || {
            let mut said = [0; 4096];
            while let Ok(len @ 1..) = from.read(&mut said) {
                if is_client && hangs_up && welcomed.load(Ordering::SeqCst) {
                    break;
                }
                if !is_client {
                    welcomed.store(true, Ordering::SeqCst);
                }
                if to.write_all(&said[..len]).is_err() {
                    break;
                }
            }
            // The other direction ends with it.
            drop((from.shutdown(Shutdown::Both), to.shutdown(Shutdown::Both)));
        });
    }
}

#[test]
fn a_wait_goes_on_although_one_server_after_another_goes() -> Tested {
    let server = Server::new();
    let pane = with(&server, "work", &["/bin/sh", "-c", "read line; exit 7"]);
    let door = Door::to(&server, 4)?;
    let args = ["resource", "wait", "--json", &pane];
    let mut wait = starts(phux_command(server.home.path(), &door.path).args(args))?;
    until("it came to the last one or gave up", || {
        let gave_up = wait.try_wait().ok()?.is_some();
        (gave_up || door.came.load(Ordering::SeqCst) > 4).then_some(())
    });
    phux(&server, &["send-keys", &pane, "now", "Enter"]).ok();
    until("it ends", || wait.try_wait().ok()?);
    let said = Said::of(wait.wait_with_output()?);
    assert_eq!(said.json()["exit"]["status"], 7, "{said:?}");
    Ok(())
}
