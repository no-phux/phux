//! What a browser link to one block shows (`phux share link`): that block, in
//! its tab and its session, and no trace of what is beside it.

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use phux_core::block::{Share, Side};
use phux_protocol::ids::ResourceKey;
use phux_protocol::policy::TransportType;

use super::guest::{size, view};
use super::*;
use crate::auth::{LinkTo, ReloadingTokenStore, mint_share_link};
use crate::policy::{PolicyEngine as _, ScopedPolicy};
use crate::test_support::peer;
use crate::workload::ReloadingWorkloadRegistry;

/// The grant that a server in paired mode gives to a browser with a link.
async fn by_link(dir: &Path, to: LinkTo) -> Tested<ConnectionGrant> {
    let tokens = dir.join("remote-tokens");
    let ends = Timestamp::now() + SignedDuration::from_hours(1);
    let made = mint_share_link(&tokens, to, ends)?;
    let store = ReloadingTokenStore::load(tokens)?;
    let secret = hex::decode(made.secret())?;
    let came = store.authenticate_browser(&secret).ok_or("no such link")?;
    let records = ReloadingWorkloadRegistry::load(dir.join("registry"))?;
    let policy = ScopedPolicy::paired(records.into());
    let peer = peer(TransportType::WebSocket);
    Ok(policy.authorize_hello(&peer, Some(&came)).await?)
}

#[tokio::test(start_paused = true)]
async fn a_link_to_a_block_shows_it_and_nothing_beside_it() -> Tested {
    let shows = async {
        let dir = tempfile::tempdir()?;
        let place = Place::new().await?;
        let shown = place.block(LINE, place.ours).await?;
        let beside = place.block(LINE, place.ours).await?;
        let elsewhere = place.block(LINE, place.theirs).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let named = Request::rename_block(beside, Some("neighbour".to_owned()));
        assert_eq!(reason(owner.apply(&named).await?), "done");
        let in_one_tab = Request::place(
            beside,
            PlaceAt::Beside {
                block: shown,
                side: Side::Right,
                share: None,
            },
        );
        assert_eq!(reason(owner.apply(&in_one_tab).await?), "done");

        let key = ResourceKey::new(*shown.as_bytes()).ok_or("no key")?;
        let grant = by_link(dir.path(), LinkTo::Block(key)).await?;
        let mut guest = place.join(&grant);

        let host = guest.ask(|request_id| {
            let read = ask::HostRead {
                request_id,
                caller: None,
                asked_by: None,
            };
            read.into()
        });
        let ToClient::HostViewed(read) = host.await?.map_err(|no| no.message)? else {
            return Err("no host".into());
        };
        let said = format!("{read:?}");
        let host = read.view.read()?;
        assert_eq!(host.sessions.len(), 1, "{host:?}");
        let session = wire::SessionKey::from_bytes(*place.ours.as_bytes());
        let read = guest.ask(|request_id| {
            let read = ask::SessionRead {
                request_id,
                caller: None,
                host: None,
                session,
                name: None,
                asked_by: None,
            };
            read.into()
        });
        let ToClient::SessionViewed(read) = read.await?.map_err(|no| no.message)? else {
            return Err("no session".into());
        };
        let said = format!("{said}{read:?}");
        let seen = read.view.read()?;
        assert_eq!((seen.tabs.len(), seen.blocks.len()), (1, 1), "{seen:?}");
        assert_eq!(seen.blocks[0].block.key.as_bytes(), shown.as_bytes());
        for hidden in [
            beside.to_string(),
            elsewhere.to_string(),
            place.theirs.to_string(),
            "neighbour".to_owned(),
            "theirs".to_owned(),
        ] {
            assert!(!said.contains(&hidden), "{hidden}: {said}");
        }

        let stream = guest.view(shown).await?.map_err(|no| no.message)?;
        for block in [beside, elsewhere] {
            for message in NAMES_A_BLOCK {
                let at = guest.here(block);
                let answer = guest.ask(|request| message(at, request)).await?;
                assert_eq!(reason(answer), "not_found");
            }
        }
        let at = guest.here(shown);
        for message in [send, lease, size] {
            let answer = guest.ask(|request| message(at, request)).await?;
            assert_eq!(reason(answer), "not_allowed");
        }
        let another = Request::open_tab(place.ours, None, &OpenTab::of(opening(LINE)?));
        for change in [
            Request::close(CloseTarget::Block(shown), 0),
            Request::rename_block(shown, Some("mine".to_owned())),
            Request::divider(shown, beside, Share::HALF),
            another,
        ] {
            let answer = guest.apply(&change).await?;
            assert_ne!(reason(answer), "done", "{change:?}");
        }
        guest.types(stream, "typed");
        // It is looked at, and what was typed is not there.
        guest
            .ask(|request| view(at, request))
            .await?
            .map_err(|no| no.message)?;
        let seen = guest.seen()?;
        assert!(!seen.iter().any(|one| one.contains("typed")), "{seen:?}");

        let closes = Request::close(CloseTarget::Block(shown), 0);
        assert_eq!(reason(owner.apply(&closes).await?), "done");
        let ended = |one: &ToClient| matches!(one, ToClient::ViewEnd(end) if end.stream == stream);
        guest.until(ended).await?;
        let gone = guest.view(shown).await?;
        assert_eq!(reason(gone), "not_found");
        Ok(())
    };
    LocalSet::new().run_until(shows).await
}
