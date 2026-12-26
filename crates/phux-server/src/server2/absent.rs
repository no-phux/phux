//! What a phone hears of this computer while its app is closed: how many blocks
//! wait for the person, and how many work ([`AWAY`]). Its card on the lock screen
//! shows it. Nothing else leaves the host, no name and no question.
//!
//! The phone says where to post that, and with which secret. It is the way that
//! 1.x has for it, so the same gateway takes it.

use std::collections::BTreeMap;
use std::time::Duration;

use phux_core::PrincipalId;
use phux_protocol::v2::host::{AWAY, AwayAsked};
use phux_resource::creator::CallFailed;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::host::{Host, Server};
use super::listeners::paired;
use super::machine::refused;
use crate::edge2::Viewer;
use crate::org_store::v2::Store;
use crate::push::live::{Counts, post};
use crate::push::{GrantValue, parse_grant};
use crate::workload::is_canonical_credential_id;

/// How often it is compared with what a card shows.
const TICK: Duration = Duration::from_secs(5);

/// Most bytes in the name of a device.
const MOST_NAME: usize = 64;

/// What is kept of it.
#[derive(Debug, Serialize, Deserialize)]
struct Left {
    /// The record that the device is here on. When that goes, so does this.
    by: PrincipalId,
    /// As the device said it.
    to: String,
}

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Absent {
    /// The connection on which each device said it. While that is there, its app
    /// shows what it sees by itself.
    said_on: BTreeMap<String, u32>,
    /// What each card was last sent.
    shows: BTreeMap<String, Counts>,
}

impl Server {
    /// `client` says what to do while it is away.
    pub(super) fn goes_away(&mut self, client: u32, ask: AwayAsked) -> Result<(), CallFailed> {
        let by = self.clients.get(&client);
        let by = by.map(|one| one.caller.actor.principal.clone());
        let by = by.ok_or_else(|| refused("the client is gone"))?;
        let device = ask.device;
        if !is_name(&device) {
            let why = "a device is named by 1 to 64 letters, digits, - and _";
            return Err(refused(why));
        }
        let left = ask.to.map(|to| {
            let to = to.to_string();
            parse_grant(to.as_bytes()).map_err(refused)?;
            serde_json::to_vec(&Left { by, to }).map_err(|why| refused(why.to_string()))
        });
        let left = left.transpose()?;
        let store = self.registry.keep_mut().store_mut();
        let store = store.map_err(|why| failed(&why))?;
        let kept = store.put_absent(&device, left.as_deref());
        kept.map_err(|why| failed(&why))?;
        self.absent.shows.remove(&device);
        self.absent.said_on.insert(device, client);
        Ok(())
    }

    /// Whom to post what now. It counts as shown from here on.
    pub(super) fn posts(&mut self) -> Vec<(GrantValue, Counts)> {
        let store = self.registry.stored().store();
        let left = store.and_then(Store::absent);
        let left = left.unwrap_or_else(|why| {
            tracing::warn!(%why, "what devices left for their absence can't be read");
            Vec::new()
        });
        let is_here = |device: &String| {
            let on = self.absent.said_on.get(device);
            on.is_some_and(|client| self.clients.contains_key(client))
        };
        let (here, away): (Vec<_>, Vec<_>) = left.into_iter().partition(|(one, _)| is_here(one));
        for (device, _) in here {
            self.absent.shows.remove(&device);
        }
        if away.is_empty() {
            return Vec::new();
        }
        let counts = self.counts();
        away.into_iter()
            .filter_map(|(device, left)| self.post_to(device, &left, counts))
            .collect()
    }

    fn post_to(
        &mut self,
        device: String,
        left: &[u8],
        counts: Counts,
    ) -> Option<(GrantValue, Counts)> {
        if self.absent.shows.get(&device) == Some(&counts) {
            return None;
        }
        let left: Left = serde_json::from_slice(left).ok()?;
        if !self.is_let_in(&left.by)? {
            self.forget_absent(&device);
            return None;
        }
        let to = parse_grant(left.to.as_bytes()).ok()?;
        self.absent.shows.insert(device, counts);
        Some((to, counts))
    }

    /// Whether whoever left it could still come in. `None`: that can't be read
    /// now.
    fn is_let_in(&self, by: &PrincipalId) -> Option<bool> {
        let PrincipalId::Credential(id) = by else {
            return Some(true);
        };
        if !is_canonical_credential_id(id) {
            return Some(false);
        }
        let grants = paired(self.records.as_ref()?)?;
        Some(grants.iter().any(|grant| grant.principal() == by))
    }

    fn forget_absent(&mut self, device: &str) {
        self.absent.said_on.remove(device);
        self.absent.shows.remove(device);
        let store = self.registry.keep_mut().store_mut();
        if let Ok(store) = store
            && let Err(why) = store.put_absent(device, None)
        {
            tracing::warn!(%why, "what a device left stays after its record");
        }
    }

    fn counts(&self) -> Counts {
        let view = self.moment().host("", &Viewer::owner());
        let sessions = view.map_or_default(|view| view.sessions);
        let blocks: usize = sessions.iter().map(|line| line.needs_you as usize).sum();
        Counts {
            waiting: blocks.saturating_add(self.approvals.waiting()),
            working: self.live.working(),
        }
    }
}

fn is_name(device: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    (1..=MOST_NAME).contains(&device.len()) && device.bytes().all(plain)
}

fn failed(why: &impl ToString) -> CallFailed {
    CallFailed::Failed {
        why: why.to_string(),
    }
}

/// Post until the server stops. One that fails is not sent again: the next
/// change says what is true then.
pub(super) async fn posts(host: Host, stop: CancellationToken) {
    let mut tick = tokio::time::interval_at(Instant::now() + TICK, TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            _ = tick.tick() => {}
        }
        for (to, counts) in host.with(|server, _| server.posts()) {
            tokio::spawn(async move {
                match post(&to, counts).await {
                    Ok(200..300) => {}
                    Ok(status) => {
                        tracing::warn!(status, method = AWAY, "the gateway refused the counts");
                    }
                    Err(why) => tracing::warn!(%why, "the counts did not reach the gateway"),
                }
            });
        }
    }
}
