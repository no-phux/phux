//! What a phone hears while its app is closed.

use phux_core::FreshKeys as _;
use phux_protocol::policy::{PeerIdentity, TransportType};
use phux_protocol::v2::client::Target;
use phux_protocol::v2::host::{AWAY, AwayAsked, JSON};
use serde_json::json;

use super::asks::{ASKS, asks_to_close, one_waits};
use super::*;
use crate::policy::{PolicyEngine as _, ScopedPolicy};
use crate::push::live::Counts;
use crate::state::OsKeys;
use crate::workload::PAIRED_DEVICE_SCOPE;

const GOOD: &str = "https://push.example/live";

/// Leave word where the counts go, as the device of that name.
fn leaves(device: &str, gateway: &str) -> Tested<impl FnOnce(u32) -> FromClient> {
    let to = json!({ "gateway": gateway, "grant": "0123456789abcdef", "host": "mini" });
    let asked = AwayAsked {
        device: device.to_owned(),
        to: Some(to),
    };
    let args = wire::Opaque::new(JSON, serde_json::to_vec(&asked)?);
    let call = |request_id| ask::BlockCall {
        request_id,
        caller: None,
        to: Box::new(Target::Host),
        method: AWAY.to_owned(),
        args,
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    Ok(|request_id| call(request_id).into())
}

impl Site {
    /// To whom something is posted now, and what.
    fn posts(&self) -> Vec<(String, Counts)> {
        let posts = self.place.host.with(|server, _| server.posts());
        posts
            .into_iter()
            .map(|(to, what)| (to.host, what))
            .collect()
    }

    /// How many devices left something.
    fn left(&self) -> Tested<usize> {
        let left = self.place.host.with(|server, _| {
            let store = server.registry.stored().store();
            store.and_then(crate::org_store::v2::Store::absent)
        });
        Ok(left?.len())
    }

    async fn until_devices(&self, count: usize) -> Tested {
        let gone = async {
            while self.devices() != count {
                tokio::task::yield_now().await;
            }
        };
        Ok(tokio::time::timeout(SOON, gone).await?)
    }
}

const fn waiting(waiting: usize) -> Counts {
    Counts {
        waiting,
        working: 0,
    }
}

/// It has no record that could be looked for later.
#[tokio::test(start_paused = true)]
async fn a_device_of_the_owners_tailnet_hears_them_while_it_is_let_in() -> Tested {
    local(async {
        let site = Site::new().await?;
        let host = &site.place.host;
        let records = host.with(|server, _| server.registry.around().records.clone());
        let policy = ScopedPolicy::paired(records.ok_or("no records")?).with_tailnet_owner(true);
        let owner = crate::auth::tailnet_owner_test_credential("me@example.com");
        let peer = PeerIdentity {
            uid: 0,
            pid: None,
            exe_path: None,
            mcp_host_key: None,
            transport: TransportType::Quic,
            source_addr: None,
        };
        let grant = policy.authorize_hello(&peer, Some(&owner)).await?;
        host.with(|server, _| server.tailnet_owner = None);
        let mut phone = site.place.join(&grant);
        let kept = phone.ask(leaves("mine", GOOD)?).await?;
        assert!(kept.is_ok(), "{kept:?}");
        phone.leave();
        assert!(site.posts().is_empty(), "nobody knows yet whether it may");
        host.with(|server, _| server.tailnet_owner = Some(true));
        assert_eq!(site.posts(), [("mini".to_owned(), waiting(0))]);
        host.with(|server, _| server.tailnet_owner = Some(false));
        assert!(site.posts().is_empty() && site.left()? == 0);
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_is_away_hears_counts_until_its_record_goes() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, id) = site.pair("phone", &[PAIRED_DEVICE_SCOPE])?;
        let mut phone = Far::dial(&way).await?;
        phone.greet().await?;
        for (device, gateway) in [("a b", GOOD), ("", GOOD), ("phone", "http://push.example")] {
            let no = phone.ask(leaves(device, gateway)?).await?;
            assert!(no.is_err(), "{device:?} at {gateway}");
        }
        let kept = phone.ask(leaves("phone", GOOD)?).await?;
        assert!(kept.is_ok(), "{kept:?}");
        assert!(site.posts().is_empty(), "it is here, and sees for itself");

        drop(phone);
        site.until_devices(0).await?;
        assert_eq!(site.posts(), [("mini".to_owned(), waiting(0))]);
        assert!(site.posts().is_empty(), "nothing is new");
        let (mut guest, _) = site.device("guest", ASKS).await?;
        let no = guest.ask(leaves("guest", GOOD)?).await?;
        assert!(no.is_err(), "only the owner's own devices");
        asks_to_close(&site, &mut guest).await?;
        one_waits(&mut site.owner()).await?;
        assert_eq!(site.posts(), [("mini".to_owned(), waiting(1))]);

        assert!(site.posts().is_empty(), "nothing is new");
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        assert!(site.posts().is_empty(), "nothing goes to who is not let in");
        assert_eq!(site.left()?, 0, "its secret is not kept");
        Ok(())
    })
    .await
}
