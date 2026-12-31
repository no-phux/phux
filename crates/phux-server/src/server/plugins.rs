//! What the server runs for plugins and for the person's `[[hooks]]`: scripts
//! that go on beside it, and commands when something happened.
//!
//! The supervisor and the dispatcher are those of 1.x. This only tells them
//! what happened, and where their files are: in the directory of this server.
//! A 1.x server that runs too would else end what this one started.

use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EventSent;
use std::path::PathBuf;
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::hooks::{Did, Heard};
use super::host::{Host, Server};
use super::makers::come_back;
use super::same;
use crate::edge::{Mismatch, Viewer};
use crate::hooks::{HookCatalog, HookDispatcher, spawn_hook_dispatcher};
use crate::plugin_startup::{Offer, PluginStartupConfig, StartupHandle, install};

/// See the module.
#[derive(Debug)]
pub(super) struct Plugins {
    hooks: HookDispatcher,
    heard: Heard,
    pub(super) scripts: StartupHandle,
}

impl Plugins {
    /// Tell the hooks what changed. `sent` is what a client gets that sees
    /// and follows everything.
    pub(super) fn hear(&mut self, sent: Result<Vec<EventSent>, Mismatch>) {
        let sent = match sent {
            Ok(sent) => sent,
            Err(why) => return tracing::error!(%why, "hooks can't be told of a change"),
        };
        for event in &sent {
            let Some(change) = event.event.change.known() else {
                continue;
            };
            for hook in self.heard.hear(event.session, change) {
                self.hooks.fire(hook);
            }
        }
    }

    /// Whose eyes the hooks have.
    pub(super) const fn viewer() -> Viewer<'static> {
        Viewer::program()
    }
}

impl Server {
    /// What hooks heard that agents do, for the next server process.
    pub(super) fn hooks_heard(&self) -> Option<Vec<Did>> {
        let plugins = self.plugins.as_ref();
        plugins.map(|plugins| plugins.heard.did())
    }

    /// Hooks hear nothing of agents while the server is replaced: what they
    /// would hear at the very end could be lost with this process.
    pub(super) const fn hold_hooks(&mut self) {
        if let Some(plugins) = &mut self.plugins {
            plugins.heard.hold();
        }
    }

    /// Hooks hear of agents again, and what they missed.
    pub(super) fn let_hooks_go(&mut self) {
        let blocks = self.known.blocks();
        // One whose creator is not back yet is as it was.
        let blocks = blocks.filter(|block| self.can_be_used(block));
        let now = blocks.map(|block| {
            let status = same::status(&self.registry.status(block.key));
            (wire::BlockKey::from_bytes(*block.key.as_bytes()), status)
        });
        let now: Vec<_> = now.collect();
        if let Some(plugins) = &mut self.plugins {
            for hook in plugins.heard.let_go(now) {
                plugins.hooks.fire(hook);
            }
        }
    }
}

/// How long after an upgrade agents are as they were. What they do is said
/// again bit by bit, such as a question only after what its agent did before.
const SETTLES_WITHIN: Duration = Duration::from_secs(2);

/// How long scripts get to end by themselves when the server is replaced.
/// Everybody who is connected waits for it.
const PAUSES_WITHIN: Duration = Duration::from_secs(1);
/// And until they are over when the server ends. The supervisor kills those
/// that go on before that.
const ENDS_WITHIN: Duration = Duration::from_secs(8);

/// The scripts that run beside the server.
#[derive(Debug)]
pub(super) struct Beside {
    scripts: StartupHandle,
    over: JoinHandle<()>,
    stop: CancellationToken,
}

impl Beside {
    /// Start what the config has. The scripts connect, so the socket is there.
    pub(super) fn start(host: &Host, config: PluginStartupConfig, socket: PathBuf) -> Self {
        let log = config.profile.join(phux_plugin::run_log::RUN_LOG_FILE);
        let hooks = config.initial_hooks(HookCatalog::default());
        let hooks = spawn_hook_dispatcher(hooks, Some(socket.clone()), Some(log));
        let stop = CancellationToken::new();
        let id = host.with(|server, _| server.id.as_bytes().to_vec());
        let given = Some(hooks.clone());
        let on = host.clone();
        let plugins = config.profile.clone();
        let offer: Offer = Box::new(move |catalog| {
            let is_new = on.with(|server, _| {
                if server.talkers.are(catalog.talkers.clone(), &plugins) {
                    server.agents.look_again();
                }
                server.makers.offer(catalog.creators.clone())
            });
            // One that is allowed again has its tiles again.
            if is_new {
                let on = on.clone();
                tokio::task::spawn_local(async move { come_back(&on, Duration::ZERO).await });
            }
        });
        let (scripts, over) = install(config, socket, id, given, offer, stop.clone());
        let goes_on = host.with(|server, _| {
            let mut heard = Heard::new(&server.known);
            let before = server.heard_before.take();
            let goes_on = before.is_some();
            if let Some(before) = before {
                heard.remember(before);
                heard.hold();
            }
            server.plugins = Some(Plugins {
                hooks,
                heard,
                scripts: scripts.clone(),
            });
            goes_on
        });
        if goes_on {
            let host = host.clone();
            tokio::task::spawn_local(async move {
                tokio::time::sleep(SETTLES_WITHIN).await;
                host.with(|server, _| server.let_hooks_go());
            });
        }
        Self {
            scripts,
            over,
            stop,
        }
    }

    /// End every script, since the next server starts its own.
    pub(super) async fn pause(&self) {
        self.scripts.pause(PAUSES_WITHIN).await;
    }

    /// Start them again: there is no next server.
    pub(super) fn resume(&self) {
        self.scripts.resume();
    }

    /// End them with the server.
    pub(super) async fn end(self) {
        self.stop.cancel();
        if tokio::time::timeout(ENDS_WITHIN, self.over).await.is_err() {
            tracing::warn!("a script of a plugin does not end");
        }
    }
}
