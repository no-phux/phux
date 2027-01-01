//! Sees that nobody stays whose record was taken back.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use super::edge::{Edge, Tell};
use super::paired::everybody;
use super::words::{Paired, ToServer};
use crate::policy::{ConnectionGrant, RegistryStamp, Revocation, WatchedConnection};
use crate::runtime::revocation::Watcher;
use crate::workload::{RegistryObservation, ReloadingWorkloadRegistry};

/// How late a round of [`Edge::watch`] may be. Then nobody here can be vouched
/// for any more.
const LATE: Duration = Duration::from_secs(10);

impl Edge {
    /// Judge until the edge ends: whenever somebody comes, and as often as a
    /// record could have changed.
    pub(super) async fn watch(&self, mut watcher: Watcher) {
        let beats = watched_over();
        let mut said = Vec::new();
        loop {
            // The thread is there as long as this.
            let _ = beats.send(true);
            let round = self.0.round.get() + 1;
            self.0.round.set(round);
            let pause = self.judge(&mut watcher, &mut said).await;
            self.0.judged.send_replace(round);
            let _ = beats.send(pause.is_some());
            let rest = async {
                match pause {
                    Some(pause) => tokio::time::sleep(pause).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = self.0.comes.notified() => {}
                () = rest => {}
            }
        }
    }

    /// Wait until everybody was judged by the records as they are now. A round that
    /// goes on already may have read them before.
    pub(super) async fn judges_again(&self) {
        let round = self.0.round.get() + 1;
        let mut judged = self.0.judged.subscribe();
        self.0.comes.notify_one();
        drop(judged.wait_for(|last| *last >= round).await);
    }

    /// Judge everybody once. How long that holds, if there is anybody. `said` is
    /// the last line about who is paired.
    async fn judge(&self, watcher: &mut Watcher, said: &mut Vec<u8>) -> Option<Duration> {
        let (numbers, proofs) = self.here();
        let is_wanted = self.0.watches.get();
        if proofs.is_empty() && !is_wanted {
            // What was said may be old when somebody comes again.
            self.say_paired(None, said).await;
            return None;
        }
        // One that nobody depends on may be missing.
        let is_needed = is_wanted || proofs.iter().any(WatchedConnection::is_on_registry);
        let registry = self.0.policy.workload_registry();
        let (verdicts, pause) = watcher.judge(registry.as_ref(), is_needed, &proofs);
        for (number, verdict) in numbers.into_iter().zip(verdicts) {
            if let Some(word) = self.judged(number, verdict) {
                self.say(&word).await;
            }
        }
        let paired = if watcher.has_given_up() {
            Some(Vec::new())
        } else {
            registry.as_deref().and_then(read)
        };
        self.say_paired(paired, said).await;
        Some(pause)
    }

    /// Everybody who has not been told to go, and what they came in with.
    fn here(&self) -> (Vec<u64>, Vec<WatchedConnection>) {
        let guests = self.0.guests.borrow();
        let here = guests.iter().filter(|(_, guest)| guest.ends.is_some());
        here.map(|(number, guest)| (*number, guest.proof.clone()))
            .unzip()
    }

    /// Say it if it is news. A list that is too long is not known: then only the
    /// owner gives what is theirs.
    async fn say_paired(&self, paired: Option<Vec<Paired>>, said: &mut Vec<u8>) {
        let line = ToServer::Paired { paired }.line();
        let line = line.or_else(|| ToServer::Paired { paired: None }.line());
        if let Some(line) = line
            && line != *said
        {
            said.clone_from(&line);
            self.tell(Tell { line, hand: None }).await;
        }
    }

    fn judged(
        &self,
        number: u64,
        verdict: Result<Option<RegistryStamp>, Revocation>,
    ) -> Option<ToServer> {
        let mut guests = self.0.guests.borrow_mut();
        let guest = guests.get_mut(&number)?;
        match verdict {
            Err(why) => {
                tracing::info!(
                    guest = number,
                    ?why,
                    "its record gives a device nothing more"
                );
                let _ = guest.ends.take()?.send(why);
                guest.cut.cancel();
                Some(ToServer::Gone {
                    gone: number,
                    why: why.into(),
                })
            }
            Ok(None) => None,
            Ok(Some(stamp)) => {
                let until =
                    |grant: &ConnectionGrant| grant.expires_at.map(jiff::Timestamp::as_second);
                let was = until(&guest.proof.grant);
                guest.proof.grant.refresh(stamp);
                let now = until(&guest.proof.grant);
                (was != now).then_some(ToServer::Stays {
                    stays: number,
                    until: now,
                })
            }
        }
    }
}

/// Ends the process when it hears nothing for too long after a `true`. It is a
/// thread, because what hangs may be the loop that everything else is in.
fn watched_over() -> Sender<bool> {
    let (beats, heard) = channel();
    std::thread::spawn(move || {
        let mut is_due = false;
        loop {
            let beat = if is_due {
                heard.recv_timeout(LATE)
            } else {
                heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match beat {
                Ok(due) => is_due = due,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    tracing::error!(
                        "the records were not looked at in time; everybody has to come again"
                    );
                    std::process::exit(1);
                }
            }
        }
    });
    beats
}

/// Everybody who is paired. `None` when that can't be read now.
fn read(registry: &ReloadingWorkloadRegistry) -> Option<Vec<Paired>> {
    match registry.observe() {
        RegistryObservation::Loaded(records) => everybody(&records),
        _ => None,
    }
}
