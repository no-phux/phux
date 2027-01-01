//! What a share says of itself, and with that who may do what: `observe` reads
//! and `input` writes, of this block and no other.

use phux_core::block::{CreatorName, EndsWith, Facts, NameError};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    CONTRACT, Declaration, Delivery, Effect, EventSpec, Flavor, MethodSpec, Need, OutputSpec,
    Repeat, SizeUnit,
};

use crate::words::{
    CHANGES, CREATOR, EDIT, FLAVOR, GREP, JSON, LIST, LONGEST_WAIT_SECS, MOVE, READ, REMOVE,
    RESTORE, WRITE,
};

/// What the block shows: the names of its files, or the one file.
pub(crate) const PAGE: &str = "page";
/// Something changed. Its body is `{"next": N}`, for [`CHANGES`] to ask after.
pub(crate) const CHANGED: &str = "share.changed";
pub(crate) const TEXT: &str = "text/plain";
pub(crate) const MARKDOWN: &str = "text/markdown";
pub(crate) const PNG: &str = "image/png";

/// A name that is written in this file or in [`crate::words`].
pub(crate) fn named<T: std::str::FromStr<Err = NameError>>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|why| unreachable!("{text}: {why}"))
}

pub(crate) fn creator() -> CreatorName {
    named(CREATOR)
}

fn method(name: &str, verb: Verb) -> MethodSpec {
    let reads = verb == Verb::Observe;
    let waits = if name == CHANGES {
        LONGEST_WAIT_SECS
    } else {
        0
    };
    MethodSpec {
        name: named(name),
        effect: if reads { Effect::Read } else { Effect::Write },
        need: Need::of(&[verb]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: if reads { Repeat::Safe } else { Repeat::Once },
        timeout_ms: (waits + 30) * 1000,
    }
}

/// What shares say of themselves.
#[must_use]
pub fn declaration() -> Declaration {
    let reads = [LIST, READ, GREP, CHANGES].map(|name| method(name, Verb::Observe));
    let writes = [WRITE, EDIT, MOVE, REMOVE, RESTORE].map(|name| method(name, Verb::Input));
    let folder = Flavor {
        name: named(FLAVOR),
        other_names: Vec::new(),
        title: "Shared folder".to_owned(),
        opens: true,
        open_need: Need::of(&[Verb::Create]),
        options_schema: None,
        options_format: named(JSON),
        outputs: vec![OutputSpec {
            name: named(PAGE),
            delivery: Delivery::Snapshot,
            formats: [TEXT, MARKDOWN, PNG].map(named).into(),
            watch: Need::of(&[Verb::Observe]),
        }],
        input: Vec::new(),
        input_need: Need::of(&[Verb::Input]),
        methods: reads.into_iter().chain(writes).collect(),
        events: vec![EventSpec {
            name: named(CHANGED),
            need: Need::of(&[Verb::Observe]),
            schema: None,
        }],
        size: SizeUnit::None,
        uses_ssh_keys: false,
        knows_reader: false,
        facts: Facts {
            placeable: true,
            needs_binding: false,
            can_be_bound_to: false,
            can_run_again: true,
            controllable: false,
            ends_with: EndsWith::Server,
            holds_server: false,
            converses: false,
        },
    };
    Declaration {
        name: creator(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        contract: CONTRACT,
        requires: std::collections::BTreeSet::new(),
        takes_flavors: false,
        flavors: vec![folder],
        methods: Vec::new(),
    }
}
