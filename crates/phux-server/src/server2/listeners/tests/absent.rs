//! What a phone hears while its app is closed.

use phux_core::FreshKeys as _;
use phux_protocol::v2::client::Target;
use phux_protocol::v2::host::{AWAY, AwayAsked, JSON};
use serde_json::json;

use super::asks::{ASKS, asks_to_close, one_waits};
use super::*;
use crate::push::live::Counts;
use crate::state::OsKeys;
use crate::workload::PAIRED_DEVICE_SCOPE;

/// Leave word where the counts go, as the device of that name.
fn leaves(device: &str, gateway: &str) -> Tested<FromClient> {
    let to = json!({ "gateway": gateway, "grant": "0123456789abcdef", "host": "mini" });
    let asked = AwayAsked {
        device: device.to_owned(),
        to: Some(to),
    };
    let call = ask::BlockCall {
        request_id: 77,
        caller: None,
        to: Box::new(Target::Host),
        method: AWAY.to_owned(),
        args: wire::Opaque::new(JSON, serde_json::to_vec(&asked)?),
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    Ok(call.into())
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

#[tokio::test(start_paused = true)]
async fn a_phone_that_is_away_hears_counts_until_its_record_goes() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, id) = site.pair("phone", &[PAIRED_DEVICE_SCOPE])?;
        let mut phone = Far::dial(&way).await?;
        phone.greet().await?;
        let good = "https://push.example/live";
        for (device, gateway) in [("a b", good), ("", good), ("phone", "http://push.example")] {
            let no = phone.ask(|_| leaves(device, gateway).unwrap()).await?;
            assert!(no.is_err(), "{device:?} at {gateway}");
        }
        let kept = phone.ask(|_| leaves("phone", good).unwrap()).await?;
        assert!(kept.is_ok(), "{kept:?}");
        assert!(site.posts().is_empty(), "it is here, and sees for itself");

        drop(phone);
        site.until_devices(0).await?;
        assert_eq!(site.posts(), [("mini".to_owned(), waiting(0))]);
        assert!(site.posts().is_empty(), "nothing is new");
        let (mut guest, _) = site.device("guest", ASKS).await?;
        let no = guest.ask(|_| leaves("guest", good).unwrap()).await?;
        assert!(no.is_err(), "only the owner's own devices");
        asks_to_close(&site, &mut guest).await?;
        one_waits(&mut site.owner()).await?;
        assert_eq!(site.posts(), [("mini".to_owned(), waiting(1))]);

        drop(guest);
        site.until_devices(0).await?;
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        assert!(site.posts().is_empty(), "nothing goes to who is not let in");
        let left = site.place.host.with(|server, _| {
            let store = server.registry.stored().store();
            store.and_then(crate::org_store::v2::Store::absent)
        })?;
        assert!(left.is_empty(), "its secret is not kept");
        Ok(())
    })
    .await
}
