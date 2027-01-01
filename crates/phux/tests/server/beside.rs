//! A creator of a test's own, which comes to the server as a program of anybody does: through the door for creators.

use std::path::Path;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use phux_creator_kit::Linked;
use phux_resource::creator::Creator;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio_util::sync::CancellationToken;

use crate::server::{SOON, in_this_thread};

/// What a creator says once it took back all that it had. The server waits for it.
const DONE: &str = "\"list_done\"";

/// It goes when this is dropped.
pub struct Beside {
    stop: CancellationToken,
    thread: Option<JoinHandle<()>>,
}

impl Beside {
    /// Has `creator` on the server at `socket`. Whoever comes to that server from
    /// now on can have a block made by it.
    pub fn of(socket: &Path, creator: Arc<dyn Creator>) -> Self {
        let (stop, socket) = (CancellationToken::new(), socket.to_owned());
        let (says, hears) = mpsc::channel();
        let stops = stop.clone();
        let thread = std::thread::spawn(move || {
            let serves = serve(&socket, creator, says);
            let all = async {
                tokio::select! { () = stops.cancelled() => {} () = serves => {} }
            };
            in_this_thread(all);
        });
        let mut said = Vec::new();
        while !said.last().is_some_and(|line: &String| line.contains(DONE)) {
            said.push(
                hears
                    .recv_timeout(SOON)
                    .unwrap_or_else(|_| panic!("{said:?}")),
            );
        }
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

/// Carries each line between the two until the server is gone, and says each
/// that went.
async fn serve(socket: &Path, creator: Arc<dyn Creator>, says: mpsc::Sender<String>) {
    let (from, mut to) = UnixStream::connect(socket).await.unwrap().into_split();
    let mut lines = BufReader::new(from).lines();
    let linked = Linked::new(creator);
    let mut link = linked.connect();
    let hears = async {
        while let Ok(Some(line)) = lines.next_line().await {
            drop(says.send(line.clone()));
            if link.send.send(line).await.is_err() {
                return;
            }
        }
    };
    let tells = async {
        while let Some(line) = link.recv.recv().await {
            if to.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                return;
            }
            drop(says.send(line));
        }
    };
    tokio::select! { () = hears => {} () = tells => {} }
}
