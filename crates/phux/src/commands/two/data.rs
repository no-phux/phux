//! The values that a 2.0 host keeps, for verbs that publish one there. A name
//! that begins with `phux.` is the server's own there, so one goes without.

use std::path::Path;
use std::process::ExitCode;

use phux_protocol::v2::DataAt;

use super::{Two, there};

fn plain(key: &str) -> &str {
    key.strip_prefix("phux.").unwrap_or(key)
}

/// What is kept under `keys`. `None` when `socket` is none of a 2.0 server; a
/// failure has said why.
pub(crate) fn read<const N: usize>(
    socket: &Path,
    json: bool,
    keys: [&str; N],
) -> Option<Result<[Option<Vec<u8>>; N], ExitCode>> {
    let (runtime, two) = there(socket.to_owned(), false)?;
    let read = async |mut two: Two| {
        let mut values = [const { None }; N];
        for (key, value) in keys.into_iter().zip(&mut values) {
            let rows = two.link.data_read(DataAt::Host, plain(key), false).await?;
            *value = rows.into_iter().next().and_then(|row| row.value);
        }
        Ok(values)
    };
    let values = two.and_then(|two| runtime.block_on(read(two)));
    Some(values.map_err(|why| why.emit(json)))
}

/// Keep `value` under `key`, likewise.
pub(crate) fn write(
    socket: &Path,
    json: bool,
    key: &str,
    value: &[u8],
) -> Option<Result<(), ExitCode>> {
    let (runtime, two) = there(socket.to_owned(), false)?;
    let write = async |mut two: Two| {
        let write = two
            .link
            .data_write(DataAt::Host, plain(key), Some(value), None);
        Ok(write.await?)
    };
    let written = two.and_then(|two| runtime.block_on(write(two)));
    Some(written.map_err(|why| why.emit(json)))
}
