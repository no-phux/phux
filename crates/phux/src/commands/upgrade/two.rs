//! The same for a 2.0 server.

use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::blocks::{Link, LinkError, Upgraded, upgrade};
use phux_protocol::v2::host::Ends;

use super::{LiveUpgrade, UpgradeAck, UpgradeEnv as _};

/// How long a server has for its welcome.
const WELCOME: Duration = Duration::from_secs(5);

impl LiveUpgrade<'_> {
    /// What can't go on is named first, and ends only with the person's word.
    pub(super) fn send_two(&mut self) -> Result<UpgradeAck, AttachError> {
        let mut may_end = Vec::new();
        loop {
            let asked = upgrade(self.socket, &may_end);
            let ends = match self.runtime.block_on(asked) {
                Ok(Upgraded::Done) => return Ok(UpgradeAck::Upgrading),
                Ok(Upgraded::Ends(ends)) => ends,
                Ok(Upgraded::Failed) => {
                    let why = "upgrade: the new program did not start, and the server goes on \
                               as it was; its log says why";
                    return Ok(UpgradeAck::Unexpected(why.to_owned()));
                }
                Err(LinkError::Refused(no)) => return Ok(UpgradeAck::Refused(no.message.clone())),
                Err(LinkError::Io(why)) => return Err(AttachError::Io(why)),
                Err(why) => return Err(AttachError::Io(std::io::Error::other(why))),
            };
            let named = named(&ends);
            if !self.confirm(&format!("end {named} and upgrade")) {
                return Ok(UpgradeAck::Refused(format!("it would end {named}")));
            }
            may_end = ends.into_iter().map(|one| one.block).collect();
        }
    }

    pub(super) fn version_of_two(&self) -> Option<String> {
        let link =
            async { tokio::time::timeout(WELCOME, Link::connect(self.socket, "phux")).await };
        let link = self.runtime.block_on(link).ok()?.ok()?;
        let version = link.program().rsplit(' ').next();
        version.map(str::to_owned)
    }
}

/// `one (why), two (why)`
fn named(ends: &[Ends]) -> String {
    let named: Vec<_> = (ends.iter())
        .map(|one| format!("{} ({})", one.name, one.why))
        .collect();
    named.join(", ")
}
