//! What one program here keeps up to date for every client: a document under a
//! key of the server.
//!
//! On a 2.0 server a key that begins with `phux.` is the server's own, so each
//! is under the name of its plugin there: `com.phux.usage/v1`.

use phux_client::attach::AttachError;
use phux_client::global_metadata;

use super::server_target::ServerTarget;

/// Why a document was not kept.
#[derive(Debug)]
pub(crate) enum NotKept {
    /// The server is not there.
    Unreachable(AttachError),
    /// It won't have it.
    Refused(String),
}

impl From<AttachError> for NotKept {
    fn from(why: AttachError) -> Self {
        Self::Unreachable(why)
    }
}

/// The documents under `keys`, in their order.
pub(crate) async fn read(
    target: &ServerTarget,
    keys: &[&str],
) -> Result<Vec<Option<Vec<u8>>>, AttachError> {
    #[cfg(feature = "line2")]
    if let Some(mut link) = two::link(target).await? {
        return two::read(&mut link, keys).await;
    }
    let mut conn = target.connect().await?;
    global_metadata::read(&mut conn, keys).await
}

pub(crate) async fn write(target: &ServerTarget, key: &str, value: Vec<u8>) -> Result<(), NotKept> {
    #[cfg(feature = "line2")]
    if let Some(mut link) = two::link(target).await? {
        return two::write(&mut link, key, &value).await;
    }
    let mut conn = target.connect().await?;
    let wrote = global_metadata::write(&mut conn, key, value).await;
    wrote.map_err(|why| match why {
        global_metadata::WriteError::Attach(why) => NotKept::Unreachable(why),
        global_metadata::WriteError::Refused(why) => NotKept::Refused(why.to_string()),
    })
}

#[cfg(feature = "line2")]
mod two {
    use phux_client::blocks::{Link, LinkError};
    use phux_config::socket::is_line_two;
    use phux_protocol::v2::DataAt;

    use super::{AttachError, NotKept, ServerTarget};

    /// `None` when it is no 2.0 server.
    pub(super) async fn link(target: &ServerTarget) -> Result<Option<Link>, AttachError> {
        match target.socket_path().filter(|path| is_line_two(path)) {
            Some(path) => Link::connect(path, "phux").await.map(Some).map_err(failed),
            None => Ok(None),
        }
    }

    pub(super) async fn read(
        link: &mut Link,
        keys: &[&str],
    ) -> Result<Vec<Option<Vec<u8>>>, AttachError> {
        let mut found = Vec::new();
        for key in keys {
            let rows = link.data_read(DataAt::Host, &named(key), false).await;
            let row = rows.map_err(failed)?.into_iter().next();
            found.push(row.and_then(|row| row.value));
        }
        Ok(found)
    }

    pub(super) async fn write(link: &mut Link, key: &str, value: &[u8]) -> Result<(), NotKept> {
        let key = named(key);
        let wrote = link.data_write(DataAt::Host, &key, Some(value), None);
        wrote.await.map_err(|why| match why {
            LinkError::Refused(no) => NotKept::Refused(no.message),
            why => NotKept::Unreachable(failed(why)),
        })
    }

    fn named(key: &str) -> String {
        format!("com.{key}")
    }

    fn failed(why: LinkError) -> AttachError {
        AttachError::Io(match why {
            LinkError::Io(why) => why,
            why => std::io::Error::other(why.to_string()),
        })
    }
}
