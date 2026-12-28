//! A record that has an end, and one that can't be read for a moment.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use phux_dial::quic::QuicDial;
use phux_protocol::wire::frame::DetachReason;
use serde_json::Value;

use super::site::{Far, Site, local, signed};
use crate::runtime::Watcher;
use crate::server2::rights::tests::guest::{Tested, lease_an_hour, view};
use crate::server2::watch::judge;
use crate::workload::{WorkloadRegistry, renew, stored_leaf_pem};

/// As an editor does it: another file, and nothing in it says that it changed.
fn replaced(path: &Path, text: &[u8]) -> Tested {
    let next = path.with_extension("next");
    std::fs::write(&next, text)?;
    std::fs::set_permissions(&next, Permissions::from_mode(0o600))?;
    Ok(std::fs::rename(next, path)?)
}

#[tokio::test(start_paused = true)]
async fn a_record_that_runs_out_ends_the_connection() -> Tested {
    local(async {
        let site = Site::new().await?;
        let registry = &site.paths.registry;
        let (mut far, id) = site.device("ends", "*").await?;
        let at = site.owner().here(site.block);
        assert_eq!(far.says(|n| lease_an_hour(at, n)).await?, "done");
        let mut records: Value = serde_json::from_slice(&std::fs::read(registry)?)?;
        let mut all = records["credentials"]
            .as_array_mut()
            .ok_or("no list")?
            .iter_mut();
        let one = all.find(|one| one["id"] == *id).ok_or("no record")?;
        one["expires_at"] = (Timestamp::now().as_second() + 2).into();
        replaced(registry, &serde_json::to_vec(&records)?)?;

        let (_, reason) = far.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationExpired));
        assert_eq!(site.devices(), 0);
        let held = |server: &mut crate::server2::host::Server| server.leases.of_who_left().count();
        assert_eq!(site.place.host.with(|server, _| held(server)), 0);
        Ok(())
    })
    .await
}

/// Whoever comes with the new key is out with one revocation, and with the old
/// one nobody is in.
#[tokio::test(start_paused = true)]
async fn a_renewed_key_ends_with_its_record() -> Tested {
    local(async {
        let site = Site::new().await?;
        let registry = &site.paths.registry;
        let (mut old, before) = site.device("renews", "observe").await?;
        let next = site.dir().join("next");
        std::fs::create_dir(&next)?;
        let (mut dial, _) = site.pair("next/other", &["observe@host"])?;
        let (identity, key) = signed(&site.paths, &next)?;
        dial.identity = Some(identity);
        assert!(!gets_in(&dial).await, "it is only signed");

        let old_one = stored_leaf_pem(&site.dir().join("renews/pem")).ok_or("no certificate")?;
        let input = [key.issued_chain_pem().ok_or("no chain")?, &old_one].concat();
        let after = renew(&site.paths, &before, input.as_bytes())?.id;
        let (_, reason) = old.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
        let mut new = Far::dial(&dial).await?;
        new.greet().await?;
        let at = site.owner().here(site.block);
        assert_eq!(new.says(|n| view(at, n)).await?, "done");
        assert_ne!(new.says(|n| lease_an_hour(at, n)).await?, "done");

        WorkloadRegistry::revoke(registry, &after)?;
        let (_, reason) = new.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
        assert!(!gets_in(&dial).await);
        assert_eq!(site.devices(), 0);
        Ok(())
    })
    .await
}

async fn gets_in(dial: &QuicDial) -> bool {
    match Far::dial(dial).await {
        Ok(mut far) => far.greet().await.is_ok(),
        Err(_) => false,
    }
}

#[tokio::test(start_paused = true)]
async fn records_that_are_broken_for_a_moment_end_nothing() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (host, guests) = (&site.place.host, &site.entry.guests);
        let registry = &site.paths.registry;
        let (mut far, _) = site.device("stays", "*").await?;
        let at = site.owner().here(site.block);
        let whole = std::fs::read(registry)?;
        let mut watcher = Watcher::new();
        for text in [&b"{"[..], &whole] {
            replaced(registry, text)?;
            judge(host, &mut watcher, guests);
            assert_eq!(far.says(|n| view(at, n)).await?, "done");
        }
        replaced(registry, b"{")?;
        judge(host, &mut Watcher::with_grace(Duration::ZERO), guests);
        let (_, reason) = far.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
        Ok(())
    })
    .await
}
