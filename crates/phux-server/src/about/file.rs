//! Bounded reads of host files. Any regular file the server's user can read.
//! Asking takes the right to type (`INPUT`), for whoever has it could `cat` it.
//! One chunk per request so a client resumes from its own offset; the final
//! chunk carries the whole-file SHA-256.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use phux_protocol::wire::frame::{ErrorCode, FileChunk, MAX_FILE_UPLOAD_CHUNK};
use tokio::sync::Semaphore;

/// Reads at once across every connection. The last piece of a file is hashed
/// with all before it, which may take long and goes on when nobody waits any
/// more.
static READERS: Semaphore = Semaphore::const_new(8);

/// Read at most `max_bytes` of the file at `path`, from `offset`.
///
/// # Errors
///
/// What kind of failure, and what to tell a person.
pub(crate) async fn read(
    path: String,
    offset: u64,
    max_bytes: u32,
) -> Result<FileChunk, (ErrorCode, String)> {
    let permit = READERS.acquire().await;
    let work = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read_chunk(Path::new(&path), offset, max_bytes)
    });
    work.await.unwrap_or_else(|join_error| {
        Err((
            ErrorCode::InternalError,
            format!("file download worker failed: {join_error}"),
        ))
    })
}

/// Read at most `max_bytes` of `path` from `offset`. The digest is computed
/// only on the chunk that reaches the end, over the file as it is then; a
/// file that changed underneath the transfer fails the client's check.
fn read_chunk(path: &Path, offset: u64, max_bytes: u32) -> Result<FileChunk, (ErrorCode, String)> {
    if !path.is_absolute() {
        return Err((
            ErrorCode::InvalidCommand,
            "file download path must be absolute".to_owned(),
        ));
    }
    let max = u64::from(max_bytes);
    if max_bytes == 0 || usize::try_from(max_bytes).is_ok_and(|max| max > MAX_FILE_UPLOAD_CHUNK) {
        return Err((
            ErrorCode::InvalidCommand,
            format!("file download chunk must be 1..={MAX_FILE_UPLOAD_CHUNK} bytes"),
        ));
    }
    // Non-blocking so opening a FIFO cannot park this blocking worker (and its
    // bulk-lane slot) waiting for a writer before the regular-file check.
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(open_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() {
        return Err((
            ErrorCode::InvalidCommand,
            "file download source is not a regular file".to_owned(),
        ));
    }
    let size = metadata.len();
    let mut data = Vec::new();
    if offset < size {
        file.seek(SeekFrom::Start(offset)).map_err(io_error)?;
        file.by_ref()
            .take(max)
            .read_to_end(&mut data)
            .map_err(io_error)?;
    }
    let read =
        u64::try_from(data.len()).map_err(|_| io_error(std::io::Error::other("chunk too long")))?;
    let sha256 = if offset.saturating_add(read) >= size {
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        Some(sha256_of(&mut file).map_err(io_error)?.into())
    } else {
        None
    };
    Ok(FileChunk { size, data, sha256 })
}

fn open_error(err: std::io::Error) -> (ErrorCode, String) {
    match err.kind() {
        std::io::ErrorKind::NotFound => (
            ErrorCode::InvalidCommand,
            "file download source does not exist".to_owned(),
        ),
        std::io::ErrorKind::PermissionDenied => (
            ErrorCode::PermissionDenied,
            "file download source is not readable by the serving user".to_owned(),
        ),
        _ => io_error(err),
    }
}

/// The SHA-256 of everything `reader` yields.
pub(crate) fn sha256_of(
    reader: &mut impl Read,
) -> std::io::Result<sha2::digest::Output<sha2::Sha256>> {
    use sha2::Digest as _;
    let mut digest = sha2::Sha256::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest.finalize())
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the owned signature is required for direct use with Result::map_err"
)]
fn io_error(err: std::io::Error) -> (ErrorCode, String) {
    (
        ErrorCode::InternalError,
        format!("file download I/O failed: {err}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn chunks_cover_the_file_and_only_the_last_carries_the_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.pptx");
        let data: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        std::fs::write(&path, &data).unwrap();

        let first = read_chunk(&path, 0, 600).unwrap();
        assert_eq!(first.size, 1000);
        assert_eq!(first.data, data[..600]);
        assert!(first.sha256.is_none());

        let last = read_chunk(&path, 600, 600).unwrap();
        assert_eq!(last.data, data[600..]);
        assert_eq!(last.sha256, Some(Sha256::digest(&data).into()));

        let past = read_chunk(&path, 5000, 600).unwrap();
        assert!(past.data.is_empty());
        assert!(past.sha256.is_some());

        let empty = dir.path().join("empty");
        std::fs::write(&empty, []).unwrap();
        let chunk = read_chunk(&empty, 0, 1).unwrap();
        assert_eq!((chunk.size, chunk.data.len()), (0, 0));
        assert_eq!(chunk.sha256, Some(Sha256::digest([]).into()));
    }

    #[test]
    fn refuses_relative_missing_directory_and_oversized_requests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"x").unwrap();
        let code = |r: Result<FileChunk, (ErrorCode, String)>| r.unwrap_err().0;
        assert_eq!(
            code(read_chunk(Path::new("f"), 0, 1)),
            ErrorCode::InvalidCommand
        );
        assert_eq!(
            code(read_chunk(&dir.path().join("missing"), 0, 1)),
            ErrorCode::InvalidCommand
        );
        assert_eq!(
            code(read_chunk(dir.path(), 0, 1)),
            ErrorCode::InvalidCommand
        );
        let over = u32::try_from(MAX_FILE_UPLOAD_CHUNK + 1).unwrap();
        assert_eq!(code(read_chunk(&path, 0, over)), ErrorCode::InvalidCommand);
        assert_eq!(code(read_chunk(&path, 0, 0)), ErrorCode::InvalidCommand);
    }

    #[test]
    fn refuses_a_fifo_without_waiting_for_a_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRWXU).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(read_chunk(&path, 0, 1)).unwrap());
        let refused = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("opening a FIFO blocked waiting for a writer");
        assert_eq!(refused.unwrap_err().0, ErrorCode::InvalidCommand);
    }
}
