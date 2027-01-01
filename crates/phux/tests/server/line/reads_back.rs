//! Reading back at a terminal, further than its client keeps by itself.

use std::io::copy;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::{Computer, Tested};
use crate::common::{PtyAttach, strip_terminal_controls};
use crate::server::{SOON, until};

/// It has printed 9000 lines since.
fn after_a_flood(here: &Computer, socket: &str) -> PtyAttach {
    let mut person = here.at_a_terminal("attach", &["--socket", socket, "work"]);
    person.await_painted(&["work"], SOON);
    person.send(b"echo oldest; seq 1 9000; echo newest-$((40+2))\r");
    person.await_painted(&["newest-42"], SOON);
    person
}

/// Copy mode's key for the first line of all.
fn goes_to_the_top(person: &mut PtyAttach) {
    let before = person.transcript().len();
    person.send(b"\x01[");
    person.send(b"g");
    until("the oldest line", || {
        let since = strip_terminal_controls(&person.transcript()[before..]);
        since.contains("oldest").then_some(())
    });
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn the_server_here_gives_the_older_lines_also_after_an_upgrade() -> Tested {
    let here = Computer::new()?;
    here.does(&["new", "--json", "-s", "work"])?;
    let socket = here.socket();
    let socket = socket.to_str().ok_or("no text")?;
    let mut person = after_a_flood(&here, socket);
    goes_to_the_top(&mut person);
    person.send(b"q");
    here.does(&["upgrade"])?;
    person.send(b"echo again-$((40+3))\r");
    person.await_painted(&["again-43"], SOON);
    goes_to_the_top(&mut person);
    Ok(())
}

/// As ssh forwards a socket: what answers is not phux.
struct Forward {
    socket: PathBuf,
    ends: Arc<Mutex<Vec<UnixStream>>>,
}

impl Forward {
    fn new(here: &Computer) -> Result<Self, Box<dyn std::error::Error>> {
        let socket = here.own();
        let listener = UnixListener::bind(&socket)?;
        let ends = Arc::new(Mutex::new(Vec::new()));
        let (to, all) = (here.socket(), Arc::clone(&ends));
        std::thread::spawn(move || -> std::io::Result<()> {
            for near in listener.incoming() {
                let (near, far) = (near?, UnixStream::connect(&to)?);
                all.lock().unwrap().push(near.try_clone()?);
                for (mut from, mut into) in [(near.try_clone()?, far.try_clone()?), (far, near)] {
                    std::thread::spawn(move || {
                        copy(&mut from, &mut into).ok();
                        into.shutdown(Shutdown::Both).ok();
                    });
                }
            }
            Ok(())
        });
        Ok(Self { socket, ends })
    }

    fn breaks(&self) -> Tested {
        std::fs::remove_file(&self.socket)?;
        for end in self.ends.lock().unwrap().drain(..) {
            end.shutdown(Shutdown::Both).ok();
        }
        Ok(())
    }
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn who_loses_the_way_to_a_server_still_reads_all_that_came() -> Tested {
    let here = Computer::new()?;
    here.does(&["new", "--json", "-s", "work"])?;
    let way = Forward::new(&here)?;
    let mut person = after_a_flood(&here, way.socket.to_str().ok_or("no text")?);
    way.breaks()?;
    goes_to_the_top(&mut person);
    Ok(())
}
