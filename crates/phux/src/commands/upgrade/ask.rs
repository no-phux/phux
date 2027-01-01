//! What is asked of the server.

use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::blocks::{Link, LinkError, Upgraded, upgrade};
use phux_protocol::v2::host::Ends;

use super::back::{Log, went_back};
use super::{LiveUpgrade, UpgradeAck};

/// How long a server has for its welcome.
const WELCOME: Duration = Duration::from_secs(5);

/// How long an upgrade takes before a person is told.
const LONG: Duration = Duration::from_secs(5);

impl LiveUpgrade<'_> {
    /// What can't go on is named first, and ends only with the person's word.
    pub(super) fn send(&self) -> Result<UpgradeAck, AttachError> {
        let log = Log::now();
        let mut may_end = Vec::new();
        loop {
            let asked = told(upgrade(self.socket, &may_end));
            let ends = match self.runtime.block_on(asked) {
                Ok(Upgraded::Done) => {
                    let back = went_back(self.socket, &log);
                    return Ok(back.map_or(UpgradeAck::Upgrading, UpgradeAck::WentBack));
                }
                Ok(Upgraded::Ends(ends)) => ends,
                Ok(Upgraded::Failed) => {
                    let why = "upgrade: the new program did not start, and the server goes on \
                               as it was; its log says why";
                    return Ok(UpgradeAck::Unexpected(why.to_owned()));
                }
                Err(LinkError::Refused(no)) => return Ok(UpgradeAck::Refused(no.message.clone())),
                Err(LinkError::Unreached(why) | LinkError::Io(why)) => {
                    return Err(AttachError::Io(why));
                }
                Err(why) => return Err(AttachError::Io(std::io::Error::other(why))),
            };
            let named = named(&ends);
            if !self.confirm(&format!("end {named} and upgrade")) {
                return Ok(UpgradeAck::Refused(format!("it would end {named}")));
            }
            may_end = ends.into_iter().map(|one| one.block).collect();
        }
    }

    pub(super) fn version(&self) -> Option<String> {
        let link =
            async { tokio::time::timeout(WELCOME, Link::connect(self.socket, "phux")).await };
        let link = self.runtime.block_on(link).ok()?.ok()?;
        Some(link.version().to_owned())
    }
}

/// Say once that it takes long, as nothing ends the wait but its end.
async fn told<T>(upgrade: impl Future<Output = T>) -> T {
    let mut upgrade = std::pin::pin!(upgrade);
    if let Ok(done) = tokio::time::timeout(LONG, &mut upgrade).await {
        return done;
    }
    eprintln!(
        "phux: the new server is still taking over what the panes hold; it does so without this command too"
    );
    upgrade.await
}

/// `one (why), two (why)`
fn named(ends: &[Ends]) -> String {
    let named: Vec<_> = (ends.iter())
        .map(|one| format!("{} ({})", one.name, one.why))
        .collect();
    named.join(", ")
}
