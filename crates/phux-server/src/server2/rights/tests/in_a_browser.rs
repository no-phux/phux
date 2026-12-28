//! Two guests of one block, each in a browser: what they see and may do, by
//! which name they are known, and how it ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use phux_protocol::policy::TransportType;

use super::guest::size;
use super::*;
use crate::auth::{BearerAdmission, ConnectionIdentity, ReloadingTokenStore};
use crate::policy::ScopedPolicy;
use crate::runtime::Watcher;
use crate::server2::listeners::Guests;
use crate::server2::watch::judge;
use crate::test_support::peer;
use crate::workload::ReloadingWorkloadRegistry;
use crate::workload::tickets::{Invite, May, end_guest, invite_to_browser};

struct Files {
    registry: PathBuf,
    tokens: PathBuf,
}

impl Files {
    fn new(dir: &Path) -> Self {
        Self {
            registry: dir.join("workload-keys"),
            tokens: dir.join("remote-tokens"),
        }
    }

    fn policy(&self) -> Tested<ScopedPolicy> {
        let records = ReloadingWorkloadRegistry::load(self.registry.clone())?;
        Ok(ScopedPolicy::paired(records.into()))
    }

    /// Invite somebody, who comes at once. Gives the id of the guest too.
    fn comes(
        &self,
        place: &Place,
        block: BlockKey,
        (name, may): (&str, May),
    ) -> Tested<(String, ConnectionIdentity)> {
        let whom = Invite {
            host: place.host.with(|server, _| server.known.host()),
            block,
            called: "plan".to_owned(),
            may,
            name: Some(name.to_owned()),
        };
        let ticket = invite_to_browser(&self.registry, &self.tokens, &whom, 3600, 600)?;
        let store = ReloadingTokenStore::load(self.tokens.clone())?;
        let secret = if name == "Ana" { [1; 32] } else { [2; 32] };
        let came = store.trade_guest_ticket(&hex::decode(&ticket.secret_hex)?, &secret);
        let mut who = ConnectionIdentity::from(peer(TransportType::WebSocket));
        let came = came.ok_or("not let in")?;
        who.bearer = Some(BearerAdmission::new(Arc::new(store), &came));
        who.credential = Some(came);
        Ok((ticket.id, who))
    }
}

#[tokio::test(start_paused = true)]
async fn guests_in_browsers_have_one_block_and_end_one_by_one() -> Tested {
    let have = async {
        let dir = crate::test_support::private_tempdir();
        let files = Files::new(dir.path());
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let beside = place.block(LINE, place.ours).await?;
        let (ana, as_ana) = files.comes(&place, block, ("Ana", May::Type))?;
        let (berta, as_berta) = files.comes(&place, block, ("Berta", May::Look))?;
        let guests = Guests::new(Arc::new(files.policy()?));
        let comes = async |who: &_| guests.who(&place.host, who).await;

        let first = comes(&as_ana).await.ok_or("Ana is not let in")?;
        let second = comes(&as_berta).await.ok_or("Berta is not let in")?;
        assert_ne!(first.grant.principal(), second.grant.principal());
        assert_eq!(
            first.caller.label.as_deref(),
            None,
            "the door says the name"
        );
        let hello = ask::Hello::new("a browser");
        let mut types = place.lets_in(first, &hello);
        let mut looks = place.lets_in(second, &hello);
        for guest in [&mut types, &mut looks] {
            guest.view(block).await?.map_err(|no| no.message)?;
            assert_eq!(reason(guest.view(beside).await?), "not_found");
            let closes = Request::close(CloseTarget::Block(block), 0);
            assert_ne!(reason(guest.apply(&closes).await?), "done");
            let another = Request::open_tab(place.ours, None, &OpenTab::of(opening(LINE)?));
            assert_ne!(reason(guest.apply(&another).await?), "done");
        }
        let at = types.here(block);
        assert_eq!(reason(types.ask(|id| send(at, id)).await?), "done");
        for message in [send, size] {
            let answer = looks.ask(|id| message(at, id)).await?;
            assert_eq!(reason(answer), "not_allowed");
        }

        // Over any other way it is a stranger.
        let mut elsewhere = as_ana.clone();
        elsewhere.peer = peer(TransportType::Quic);
        assert!(comes(&elsewhere).await.is_none());

        let mut watcher = Watcher::new();
        let here = |id: u32| {
            place
                .host
                .with(|server, _| server.clients.contains_key(&id))
        };
        judge(&place.host, &mut watcher, &guests);
        assert!(here(types.id) && here(looks.id));
        // Nobody of them is in the registry, so it may be missing.
        assert!(!files.registry.exists());
        let mut at_once = Watcher::with_grace(Duration::ZERO);
        judge(&place.host, &mut at_once, &guests);
        assert!(!at_once.has_given_up());
        assert!(here(types.id) && here(looks.id));
        end_guest(&files.registry, &files.tokens, &ana)?;
        judge(&place.host, &mut watcher, &guests);
        assert!(!here(types.id), "an open connection ends too");
        assert!(here(looks.id), "one end is not the other's");
        assert!(comes(&as_ana).await.is_none());
        assert!(comes(&as_berta).await.is_some());

        // Also while the pairing store can't be read.
        std::fs::write(&files.tokens, "{")?;
        judge(&place.host, &mut watcher, &guests);
        assert!(here(looks.id), "that alone ends nobody");
        assert!(end_guest(&files.registry, &files.tokens, &berta).is_err());
        judge(&place.host, &mut watcher, &guests);
        assert!(!here(looks.id), "the list of guests says it");
        Ok(())
    };
    LocalSet::new().run_until(have).await
}
