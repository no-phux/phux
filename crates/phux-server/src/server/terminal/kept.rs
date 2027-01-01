//! `[restore] scrollback`: the last lines of a terminal, which its next run
//! shows above its own when the server went without a goodbye ([`Files`]).
//!
//! Only core knows which terminals there still are and what they are called,
//! and only here is it known what runs in them. Lines are written once both
//! say that they may be.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_config::RestoreCfg;
use phux_core::TerminalLaunch;
use phux_core::block::{BlockKey, Model};
use phux_terminal_api::KeepScrollback;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::super::host::Host;
use super::lock;
use crate::kept_lines::{Files, SWEEP};

/// How long the last engines get to hand over what they show.
const LAST_LINES: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub(super) struct Kept {
    files: Arc<Files<BlockKey>>,
    /// The sessions, terminals and programs that it is off for.
    exclude: Vec<String>,
    seen: Mutex<Seen>,
    /// The engines that may still hand something over.
    engines: TaskTracker,
    stop: CancellationToken,
}

/// What the last look at the records found.
#[derive(Debug, Default)]
struct Seen {
    may_be_kept: BTreeSet<BlockKey>,
    /// The lines of those that nobody looked at yet.
    waiting: BTreeMap<BlockKey, Vec<u8>>,
}

impl Kept {
    /// In the server's own directory, if the person wants it.
    pub(super) fn open(dir: &Path, restore: &RestoreCfg) -> Option<Arc<Self>> {
        let files = Files::open(dir.join("scrollback"), restore.scrollback)?;
        Some(Arc::new(Self {
            files,
            exclude: restore.scrollback_exclude.clone(),
            seen: Mutex::default(),
            engines: TaskTracker::new(),
            stop: CancellationToken::new(),
        }))
    }

    /// Look at the records now, and from here on every second.
    pub(super) fn follow(self: Arc<Self>, host: Host) {
        self.look(&host);
        tokio::task::spawn_local(self.stop.clone().run_until_cancelled_owned(async move {
            loop {
                tokio::time::sleep(SWEEP).await;
                self.look(&host);
            }
        }));
    }

    /// Write the last of it, once every program is gone.
    pub(super) async fn finish(&self, host: &Host) {
        self.stop.cancel();
        self.engines.close();
        if tokio::time::timeout(LAST_LINES, self.engines.wait())
            .await
            .is_err()
        {
            tracing::warn!("the last lines of some terminals are not kept");
        }
        self.look(host);
        self.files.finish().await;
    }

    fn look(&self, host: &Host) {
        let may_be_kept = host.with(|server, _| self.may_be_kept(server.registry.model()));
        let mut seen = lock(&self.seen);
        for (block, text) in std::mem::take(&mut seen.waiting) {
            if may_be_kept.contains(&block) {
                self.files.save(block, text);
            }
        }
        self.files.only(|block| may_be_kept.contains(&block));
        seen.may_be_kept = may_be_kept;
    }

    fn may_be_kept(&self, model: &Model) -> BTreeSet<BlockKey> {
        let blocks = model.blocks().filter(|block| {
            let session = model.session(block.session);
            let names = [session.map(|it| it.name.as_str()), block.name.as_deref()];
            !names.into_iter().flatten().any(|name| self.excludes(name))
        });
        blocks.map(|block| block.key).collect()
    }

    fn excludes(&self, name: &str) -> bool {
        self.exclude.iter().any(|one| one == name)
    }

    /// What the next run of this terminal shows first, and what its engine is
    /// to hand over. A program that is excluded has neither.
    pub(super) fn of(
        self: &Arc<Self>,
        block: BlockKey,
        launch: &TerminalLaunch,
    ) -> Option<OneKept> {
        let program = launch.argv.first();
        let program = program.and_then(|program| program.rsplit('/').next());
        let kept = OneKept {
            kept: self.clone(),
            block,
        };
        if program.is_some_and(|program| self.excludes(program)) {
            self.files.only(|other| other != block);
            return None;
        }
        Some(kept)
    }

    fn save(&self, block: BlockKey, text: Vec<u8>) {
        let mut seen = lock(&self.seen);
        if seen.may_be_kept.contains(&block) {
            self.files.save(block, text);
        } else {
            seen.waiting.insert(block, text);
        }
    }
}

/// The lines of one terminal.
#[derive(Debug, Clone)]
pub(super) struct OneKept {
    kept: Arc<Kept>,
    block: BlockKey,
}

impl OneKept {
    /// What it showed last, above a screen of so many rows.
    pub(super) fn seed(&self, rows: u16) -> Vec<u8> {
        self.kept.files.seed(self.block, rows)
    }

    pub(super) fn ask(self) -> KeepScrollback {
        let engine = self.kept.engines.token();
        KeepScrollback {
            lines: self.kept.files.lines,
            save: Rc::new(move |text| {
                let _until_it_is_dropped = &engine;
                self.kept.save(self.block, text);
            }),
        }
    }
}
