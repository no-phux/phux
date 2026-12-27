//! What a browser link to one block shows (`phux share link`): that block, in
//! its tab and its session, and no trace of what is beside it.

use std::path::Path;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use phux_core::block::{Share, Side};
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::policy::TransportType;

use super::guest::{size, view};
use super::*;
use crate::auth::{ConnectionIdentity, LinkTo, ReloadingTokenStore, mint_share_link};
use crate::policy::{PolicyEngine as _, ScopedPolicy};
use crate::runtime::Watcher;
use crate::server2::listeners::Guests;
use crate::server2::watch::judge;
use crate::test_support::peer;
use crate::workload::ReloadingWorkloadRegistry;

/// Who comes with a new link, and the policy of a server in paired mode.
fn comes(dir: &Path, to: LinkTo) -> Tested<(ConnectionIdentity, ScopedPolicy)> {
    let tokens = dir.join("remote-tokens");
    let ends = Timestamp::now() + SignedDuration::from_hours(1);
    let made = mint_share_link(&tokens, to, ends)?;
    let store = ReloadingTokenStore::load(tokens)?;
    let secret = hex::decode(made.secret())?;
    let came = store.authenticate_browser(&secret).ok_or("no such link")?;
    let records = ReloadingWorkloadRegistry::load(dir.join("registry"))?;
    let policy = ScopedPolicy::paired(records.into());
    let mut identity = ConnectionIdentity::from(peer(TransportType::WebSocket));
    identity.credential = Some(came);
    Ok((identity, policy))
}

/// The grant that it gives to a browser with a link.
async fn by_link(dir: &Path, to: LinkTo) -> Tested<ConnectionGrant> {
    let (who, policy) = comes(dir, to)?;
    let grant = policy.authorize_hello(&who.peer, who.credential.as_ref());
    Ok(grant.await?)
}

fn reads_host(request_id: u32) -> FromClient {
    let read = ask::HostRead {
        request_id,
        caller: None,
        asked_by: None,
    };
    read.into()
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

        let ToClient::HostViewed(read) = guest.ask(reads_host).await?.map_err(|no| no.message)?
        else {
            return Err("no host".into());
        };
        let said = format!("{read:?}");
        let host = &read.view;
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

/// A block that its creator takes back and offers again has the key it had, and
/// is as old as the second time. The store of links is told nothing here, as
/// when it could not be written.
#[tokio::test(start_paused = true)]
async fn an_old_link_does_not_show_what_has_the_key_later() -> Tested {
    let refused = async {
        let dir = tempfile::tempdir()?;
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let block_key = ResourceKey::new(*block.as_bytes()).ok_or("no key")?;
        let session = SessionKey::new(*place.ours.as_bytes()).ok_or("no key")?;
        let (to_block, policy) = comes(dir.path(), LinkTo::Block(block_key))?;
        let (to_session, _) = comes(dir.path(), LinkTo::Session(session))?;
        let guests = Guests::new(Arc::new(policy));
        let is_in = async |who: &_| guests.who(&place.host, who).await.is_some();
        for link in [&to_block, &to_session] {
            assert!(is_in(link).await);
            let mut older = link.clone();
            let made = older.credential.as_mut().ok_or("no link")?;
            made.issued_at -= SignedDuration::from_hours(1);
            assert!(!is_in(&older).await, "made before what it names");
        }
        let mut owner = place.join(&ConnectionGrant::owner());
        let closes = Request::close(CloseTarget::Block(block), 0);
        assert_eq!(reason(owner.apply(&closes).await?), "done");
        assert!(!is_in(&to_block).await, "it is closed");
        assert!(is_in(&to_session).await);
        Ok(())
    };
    LocalSet::new().run_until(refused).await
}

/// The same for who is there already when the block comes again.
#[tokio::test(start_paused = true)]
async fn an_open_view_goes_when_something_else_has_the_key() -> Tested {
    let goes = async {
        let dir = tempfile::tempdir()?;
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let key = ResourceKey::new(*block.as_bytes()).ok_or("no key")?;
        let (came, policy) = comes(dir.path(), LinkTo::Block(key))?;
        let guests = Guests::new(Arc::new(policy));
        let who = guests.who(&place.host, &came).await.ok_or("not let in")?;
        let mut viewer = place.lets_in(who, &ask::Hello::new("a browser"));
        viewer.view(block).await?.map_err(|no| no.message)?;
        let mut watcher = Watcher::new();
        let mut stays = || {
            judge(&place.host, &mut watcher, &guests);
            place
                .host
                .with(|server, _| server.clients.contains_key(&viewer.id))
        };
        assert!(stays());
        // As if what it looks at were younger.
        place.host.with(|server, _| {
            let client = server.clients.get_mut(&viewer.id);
            let link = client.and_then(|one| one.link.as_mut());
            link.map(|link| link.made -= SignedDuration::from_hours(1))
        });
        assert!(!stays());
        Ok(())
    };
    LocalSet::new().run_until(goes).await
}
