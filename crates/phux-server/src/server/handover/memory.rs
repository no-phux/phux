//! What a server knows of its clients that is in no record, and that they
//! notice when it is gone: one that lost its connection asks again under the
//! same id, and that may not happen twice.

use phux_config::KeepAwake;
use phux_core::Stamp;
use phux_core::block::{BlockKey, CreatorName};
use phux_resource::creator::Size;
use serde::{Deserialize, Serialize};

use super::file::Typed;
use crate::server::answers::Judged;
use crate::server::hooks::Did;
use crate::server::host::Server;
use crate::server::lease::Held;
use crate::server::send::Said;
use crate::server::typed_on::Typing;

/// What one server process tells the next last of all.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Memory {
    /// What was typed while nobody could take it.
    pub(super) typed: Vec<Typed>,
    /// What became of input, the oldest first.
    sent: Vec<Said>,
    /// How much was typed on each connection, the oldest first.
    typing: Vec<Typing>,
    /// What became of answers, the oldest first.
    judged: Vec<Judged>,
    /// Who alone may type for a while.
    leases: Vec<Held>,
    /// What a client chose instead of what the configuration says.
    awake: Option<KeepAwake>,
    /// Creators that the server started, whose parent it stays.
    makers: Vec<(CreatorName, u32)>,
    /// What each block goes back to once nobody shows it.
    sizes: Vec<(BlockKey, Size)>,
    /// What hooks heard that agents do. A server that says nothing of it told
    /// them, or had none.
    hooks: Option<Vec<Did>>,
}

impl Memory {
    /// The creators among the children of this process.
    pub(super) fn maker_pids(&self) -> impl Iterator<Item = i32> {
        let pids = self.makers.iter().map(|(_, pid)| i32::try_from(*pid));
        pids.filter_map(Result::ok)
    }
}

impl Server {
    /// Whether everyone was told what became of what they sent.
    pub(in crate::server) fn owes_nothing(&self) -> bool {
        let mut clients = self.clients.values();
        let calls = clients.any(|client| client.calls > client.listens);
        !calls && !self.sent.is_waited_for() && !self.answers.is_waited_for()
    }

    /// What it knows once no client is left.
    pub(super) fn memory(&self, typed: Vec<Typed>) -> Memory {
        Memory {
            typed,
            sent: self.sent.all().collect(),
            typing: self.typing().collect(),
            judged: self.answers.all().collect(),
            leases: self.leases.for_a_while().collect(),
            awake: self.awake.asked,
            makers: self.makers_there(),
            sizes: self.sizes.kept().collect(),
            hooks: self.hooks_heard(),
        }
    }

    /// Know it again, before there is a client.
    pub(super) fn remember(&mut self, memory: Memory, now: Stamp) {
        self.sent.remember(memory.sent);
        self.remember_typing(memory.typing);
        self.answers.remember(memory.judged);
        self.awake.asked = memory.awake;
        for (creator, pid) in memory.makers {
            self.started(creator, pid);
        }
        self.sizes.remember(memory.sizes);
        self.heard_before = memory.hooks;
        for held in memory.leases {
            self.hold_again(held, now);
        }
        self.type_again(memory.typed);
    }
}
