//! Keeps up with the branch of the folder that a terminal's program is in.

use std::path::PathBuf;

use tokio::task::JoinHandle;

use crate::about;

/// Reads one at a time, however often the program settles meanwhile.
#[derive(Debug, Default)]
pub(super) struct Branch {
    /// The folder to read next.
    unread: Option<PathBuf>,
    reading: Option<JoinHandle<Option<String>>>,
}

impl Branch {
    /// The program settled in `folder`, or a command ended there.
    pub(super) fn settled(&mut self, folder: PathBuf) {
        self.unread = Some(folder);
        self.read_next();
    }

    fn read_next(&mut self) {
        if self.reading.is_some() {
            return;
        }
        self.reading = self.unread.take().map(|folder| {
            let read = async { about::branch::of(folder).await.map(|(_, name)| name) };
            tokio::task::spawn_local(read)
        });
    }

    /// The next one that was read.
    pub(super) async fn next(&mut self) -> Option<String> {
        let Some(reading) = &mut self.reading else {
            return std::future::pending().await;
        };
        let name = reading.await.ok().flatten();
        self.reading = None;
        self.read_next();
        name
    }
}
