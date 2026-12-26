//! Git's branch of a folder that a program is in.

use std::path::PathBuf;

use tokio::sync::Semaphore;

/// Folders looked at at once. One may be on a disk that does not answer.
static READERS: Semaphore = Semaphore::const_new(4);
/// Bytes of a branch's name that are told.
const MAX_BRANCH: usize = 256;

/// The `HEAD` file of the checkout that `folder` is in, and the branch it names.
/// Off the server's thread, as a disk may not answer.
pub(crate) async fn of(folder: PathBuf) -> Option<(PathBuf, String)> {
    let permit = READERS.acquire().await.ok()?;
    let read = tokio::task::spawn_blocking(move || {
        // Held until the disk answers.
        let _permit = permit;
        phux_git::head(&folder)
    });
    let (file, mut name) = read.await.ok()??;
    name.truncate(name.floor_char_boundary(MAX_BRANCH));
    Some((file, name))
}
