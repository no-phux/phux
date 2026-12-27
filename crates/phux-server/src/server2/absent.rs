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
use super::rights::Rights;
use crate::auth::is_tailnet_owner_id;
use crate::edge2::Viewer;
use crate::org_store::v2::Store;
use crate::policy::ConnectionGrant;
use crate::push::live::{Counts, post};
use crate::push::{GrantValue, parse_grant};

/// How often it is compared with what a card shows.
const TICK: Duration = Duration::from_secs(5);

/// Most bytes in the name of a device.
const MOST_NAME: usize = 64;

/// What is kept of it.
#[derive(Debug, Serialize, Deserialize)]
struct Left {
    /// The record that the device is here on. When that goes, so does this.
    by: PrincipalId,
    to: GrantValue,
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
            let to = parse_grant(to.to_string().as_bytes()).map_err(refused)?;
            serde_json::to_vec(&Left { by, to }).map_err(|why| refused(why.to_string()))
        });
        let left = left.transpose()?;
        let store = self.registry.keep_mut().store_mut();
        let store = store.map_err(|why| failed(&why))?;
        let kept = store.put_absent(&device, left.as_deref());
        kept.map_err(|why| failed(&why))?;
        self.absent.shows.remove(&device);
        if left.is_some() {
            self.absent.said_on.insert(device, client);
        } else {
            self.absent.said_on.remove(&device);
        }
        Ok(())
    }

    /// Whom to post what now. It counts as shown from here on.
    pub(super) fn posts(&mut self) -> Vec<(GrantValue, Counts)> {
        let left = self.left_by_devices();
        if left.is_empty() {
            return Vec::new();
        }
        let counts = self.counts();
        let mut posts = Vec::new();
        for (device, to) in left {
            let on = self.absent.said_on.get(&device);
            if on.is_some_and(|client| self.clients.contains_key(client)) {
                self.absent.shows.remove(&device);
            } else if self.absent.shows.insert(device, counts) != Some(counts) {
                posts.push((to, counts));
            }
        }
        posts
    }

    /// What devices left that may still hear it. That of any other is not kept.
    fn left_by_devices(&mut self) -> Vec<(String, GrantValue)> {
        let store = self.registry.stored().store();
        let left = store.and_then(Store::absent).unwrap_or_else(|why| {
            tracing::warn!(%why, "what devices left for their absence can't be read");
            Vec::new()
        });
        if left.is_empty() {
            return Vec::new();
        }
        let paired = self.registry.around().records.as_deref().and_then(paired);
        let mut may = Vec::new();
        for (device, left) in left {
            let left = serde_json::from_slice::<Left>(&left).ok();
            let hears = left.as_ref().map_or(Some(false), |left| {
                self.may_hear(&left.by, paired.as_deref())
            });
            match (hears, left) {
                (Some(true), Some(left)) => may.push((device, left.to)),
                (Some(false), _) => self.forget_absent(&device),
                _ => {}
            }
        }
        may
    }

    /// Whether whoever left it could still ask for it. `None`: that can't be
    /// read now.
    fn may_hear(&self, by: &PrincipalId, paired: Option<&[ConnectionGrant]>) -> Option<bool> {
        let PrincipalId::Credential(id) = by else {
            return Some(true);
        };
        if is_tailnet_owner_id(id) {
            return self.tailnet_owner;
        }
        let mut theirs = paired?.iter().filter(|grant| grant.principal() == by);
        Some(theirs.any(|grant| Rights::new(grant, false, &self.known).approves()))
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
