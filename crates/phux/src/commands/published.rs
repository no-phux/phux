//! What one program here keeps up to date for every client: a document under a
//! key of the server.
//!
//! A key that begins with `phux.` is the server's own, so each is under the name
//! of its plugin: `com.phux.usage/v1`.

use std::path::Path;

use phux_client::attach::AttachError;
use phux_client::blocks::{Link, LinkError};
use phux_protocol::v2::DataAt;

/// Why a document was not kept.
#[derive(Debug)]
pub(crate) enum NotKept {
    /// The server is not there.
    Unreachable(AttachError),
    /// It won't have it.
    Refused(String),
}

/// The documents under `keys`, in their order.
pub(crate) async fn read(
    socket: &Path,
    keys: &[&str],
) -> Result<Vec<Option<Vec<u8>>>, AttachError> {
    let mut link = Link::connect(socket, "phux").await.map_err(failed)?;
    let mut found = Vec::new();
    for key in keys {
        let rows = link.data_read(DataAt::Host, &named(key), false).await;
        let row = rows.map_err(failed)?.into_iter().next();
        found.push(row.and_then(|row| row.value));
    }
    Ok(found)
}

pub(crate) async fn write(socket: &Path, key: &str, value: Vec<u8>) -> Result<(), NotKept> {
    let link = Link::connect(socket, "phux").await;
    let mut link = link.map_err(|why| NotKept::Unreachable(failed(why)))?;
    let key = named(key);
    let wrote = link.data_write(DataAt::Host, &key, Some(&value), None);
    wrote.await.map(drop).map_err(|why| match why {
        LinkError::Refused(no) => NotKept::Refused(no.message),
        why => NotKept::Unreachable(failed(why)),
    })
}

fn named(key: &str) -> String {
    format!("com.{key}")
}

fn failed(why: LinkError) -> AttachError {
    AttachError::Io(match why {
        LinkError::Unreached(why) | LinkError::Io(why) => why,
        why => std::io::Error::other(why.to_string()),
    })
}
