//! A device asks for what the owner allows each time.

use phux_client_core::blocks::Request;
use phux_core::block::CloseTarget;
use phux_protocol::approvals::Approval;
use phux_protocol::wire::frame::DetachReason;

use super::site::{Far, SOON, Site, local};
use crate::server2::approvals::tests::{decides, waits};
use crate::server2::rights::tests::guest::{Guest, Tested, change};
use crate::workload::WorkloadRegistry;

pub(super) const ASKS: &str = "observe,?terminate";

/// What comes over the network takes its time.
pub(super) async fn one_waits(owner: &mut Guest) -> Tested<Approval> {
    let comes = async {
        loop {
            if let Some(one) = waits(owner).await?.pop() {
                return Ok(one);
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(SOON, comes).await?
}

/// It asks to close the block of the session for guests.
pub(super) async fn asks_to_close(site: &Site, far: &mut Far) -> Tested {
    let close = Request::close(CloseTarget::Block(site.block), 0);
    far.send(change(&close, 1)?).await
}

fn is_there(site: &Site) -> bool {
    let host = &site.place.host;
    host.with(|server, _| server.known.block(site.block).is_some())
}

#[tokio::test(start_paused = true)]
async fn the_owner_answers_a_device() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut owner = site.owner();
        for (approve, answer) in [(false, "denied"), (true, "done")] {
            let (mut far, _) = site.device(answer, ASKS).await?;
            asks_to_close(&site, &mut far).await?;
            let one = one_waits(&mut owner).await?;
            assert!(is_there(&site), "it waits");
            let decided = decides(&mut owner, &one, approve).await?;
            decided.map_err(|no| no.message)?;
            assert_eq!(far.answer().await?, answer);
            assert_eq!(is_there(&site), !approve);
        }
        Ok(())
    })
    .await
}

/// A yes that comes after the record went does nothing.
#[tokio::test(start_paused = true)]
async fn what_waits_goes_with_the_record() -> Tested {
    local(async {
        let site = Site::new().await?;
        let mut owner = site.owner();
        let (mut far, id) = site.device("goes", ASKS).await?;
        asks_to_close(&site, &mut far).await?;
        let one = one_waits(&mut owner).await?;
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        let (_, reason) = far.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
        assert!(decides(&mut owner, &one, true).await?.is_err());
        assert!(waits(&mut owner).await?.is_empty());
        assert!(is_there(&site));
        Ok(())
    })
    .await
}
