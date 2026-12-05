//! Daemon lifetime and bounded progress, independent of the input admission lane.
use std::collections::{HashMap, HashSet};
use std::net::Shutdown;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Child;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use super::{Daemon, Event, Pane, STARTUP_PANE, budget::Budget};
use crate::{
    grid::Grids,
    rpc::{Nvim, read_loop},
};

pub fn run(socket: &Path, args: &[String]) -> std::io::Result<()> {
    let listener = UnixListener::bind(socket)?;
    let (tx, rx) = channel();
    super::io::spawn_acceptor(listener, tx.clone(), Budget::default());
    let first = rx.recv_timeout(Duration::from_secs(10)).ok();
    let (nvim, stdout) = Nvim::spawn(args)?;
    let reader = tx.clone();
    std::thread::spawn(move || {
        read_loop(stdout, |m| {
            let _ = reader.send(Event::Nvim(m));
        });
        let _ = reader.send(Event::NvimExited);
    });
    let mut daemon = Daemon {
        nvim,
        events: tx,
        grids: Grids::default(),
        panes: vec![Pane {
            id: STARTUP_PANE,
            terminal: None,
            win: None,
            surface: None,
            last_asked: (0, 0, 0),
        }],
        next_pane: 1,
        socket: socket.to_owned(),
        current: 0,
        delivery: super::delivery::Delivery::default(),
        delivery_req: None,
        continuation_req: None,
        continuation_retry: Instant::now(),
        started: Instant::now(),
        chan_req: 0,
        setup_req: 0,
        ready: false,
        asked: HashSet::new(),
        closing: HashSet::new(),
        reopening: HashSet::new(),
        splits: HashMap::new(),
        editor_size: (0, 0),
        done: false,
    };
    if let Some(event) = first {
        daemon.handle(event);
        daemon.attach();
        daemon.drive(&rx);
    }
    daemon.shutdown();
    Ok(())
}

impl Daemon {
    fn drive(&mut self, rx: &Receiver<Event>) {
        while !self.done {
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.tick();
        }
    }

    fn tick(&mut self) {
        let startup_stalled =
            !self.ready && self.started.elapsed() >= super::delivery::PROGRESS_TIMEOUT;
        if !self.nvim.healthy() || startup_stalled || self.delivery.expired(Instant::now()) {
            eprintln!(
                "phux-nvim: processing progress deadline or RPC write failed; remaining input refused"
            );
            self.done = true;
            return;
        }
        if !self.done {
            self.pump_delivery();
        }
    }

    fn shutdown(&mut self) {
        for pane in self.delivery.cancel() {
            eprintln!("phux-nvim: refused unfinished input from pane {pane}: editor stopped");
        }
        for pane in &self.panes {
            if let Some(surface) = &pane.surface {
                let _ = surface.stream.shutdown(Shutdown::Both);
            }
        }
        stop_child(&mut self.nvim.child);
    }
}

fn stop_child(child: &mut Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        // SAFETY: our unreaped child retains this recorded PID, even if zombie.
        unsafe { libc::kill(pid, libc::SIGHUP) };
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill(); // only our own recorded embedded child
    let _ = child.wait();
}
