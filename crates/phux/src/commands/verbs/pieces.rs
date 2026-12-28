//! One end of a file on its way in pieces. Every piece can be asked for and
//! sent again, so a line that breaks and a server that has no time only cost
//! time; whoever waits says how much.

use phux_client::blocks::LinkError;
use phux_protocol::v2::host::{FileAsked, Put};
use phux_protocol::wire::frame::{ErrorCode, FileChunk, FileUploadAck, UPLOAD_CHUNK_RETRY_TEXT};
use tokio::time::{sleep, timeout};

use super::place::linked_there;
use super::{BACK_WITHIN, LOOK_AGAIN, Server};
use crate::commands::attach::far::Far;

pub(super) struct End {
    pub(super) server: Server,
    /// The way there, if this side opened one. It dials for each connection.
    _way: Option<Far>,
    /// The computer that the server of `server` passes on to.
    passed_to: Option<String>,
}

impl End {
    pub(super) const fn new(server: Server, way: Option<Far>) -> Self {
        Self {
            server,
            _way: way,
            passed_to: None,
        }
    }

    pub(super) const fn passed_to(server: Server, computer: String) -> Self {
        Self {
            server,
            _way: None,
            passed_to: Some(computer),
        }
    }

    pub(super) async fn read(&mut self, asked: &FileAsked) -> Result<FileChunk, LinkError> {
        loop {
            match self.server.link.read_file(asked).await {
                Err(why) if why.is_lost() => self.comes_back(why).await?,
                answer => return answer,
            }
        }
    }

    pub(super) async fn put(&mut self, put: &Put) -> Result<FileUploadAck, LinkError> {
        loop {
            match self.server.link.put_file(put).await {
                Err(why) if why.is_lost() => self.comes_back(why).await?,
                Err(why) if is_busy(&why) => sleep(LOOK_AGAIN).await,
                answer => return answer,
            }
        }
    }

    /// Have the server forget what it has of a file that will not be whole: no
    /// file has the digest of this last piece. Where nobody takes it, the server
    /// clears up by itself in time.
    pub(super) async fn forget(&mut self, sent: Put) {
        let last = Put {
            data: Vec::new().into(),
            sha256: Some([0; 32]),
            ..sent
        };
        drop(self.server.link.put_file(&last).await);
    }

    /// Connect again after `why`, which is what is wrong if nobody is there.
    async fn comes_back(&mut self, why: LinkError) -> Result<(), LinkError> {
        // One that breaks at once each time is not asked without a pause.
        sleep(LOOK_AGAIN).await;
        let link = match &self.passed_to {
            None => self.server.next_server().await,
            Some(computer) => {
                let there = async {
                    loop {
                        if let Ok(there) = linked_there(&self.server, computer).await {
                            return there.link;
                        }
                        sleep(LOOK_AGAIN).await;
                    }
                };
                timeout(BACK_WITHIN, there).await.ok()
            }
        };
        self.server.link = link.ok_or(why)?;
        Ok(())
    }
}

/// Whether it refused only for now.
fn is_busy(why: &LinkError) -> bool {
    matches!(why, LinkError::Refused(no)
        if no.code == ErrorCode::ResourceExhausted && no.message.contains(UPLOAD_CHUNK_RETRY_TEXT))
}
