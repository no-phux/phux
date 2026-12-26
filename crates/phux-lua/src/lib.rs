//! A Lua 5.1 runtime for Rex configuration files, plugins, and scripts.
//!
//! [Rex](https://www.superlogical.com/rex) extends itself with Lua: an
//! `init.lua` binds keys and defines actions, plugins add more, and scripts
//! run with `rex do`. This crate runs that Lua on phux. It implements the
//! global `rex` table as Rex documents it, in a PUC Lua 5.1 like Rex's own,
//! and turns every call into a [`Host`] call in Rex's vocabulary. A host
//! maps those onto phux: [`PhuxHost`] covers what a phux server can do, and
//! a client adds what only a client can, such as focus, zoom, floating
//! panes, and prompts.
//!
//! The runtime core (the Lua state, the `rex` table and its phase rules)
//! knows phux only through [`Host`]. [`PhuxHost`] and phux's `rex` command
//! sit behind the default `phux` feature; a host that brings its own
//! [`Host`], such as Rune or the server, turns it off and builds without
//! the phux client library.

#![deny(missing_docs)]
#![deny(unsafe_code)]

mod api;
pub mod args;
#[cfg(feature = "decision-inbox")]
pub mod attention;
pub mod caps;
pub mod client;
mod exec;
pub mod host;
pub mod json;
pub mod keys;
#[cfg(feature = "phux")]
mod phux;
#[cfg(feature = "phux")]
mod rex;
mod runtime;
mod sandbox;
pub mod shim;
#[cfg(feature = "line2")]
mod two;
pub mod worker;

pub use caps::{Capabilities, Denied, Grant};
pub use host::{
    Answer, ApiError, Args, EventSink, Host, HostEvent, Level, Listen, Origin, PickItem, Prompt,
    PromptText, Scope,
};
#[cfg(feature = "phux")]
pub use phux::PhuxHost;
#[cfg(feature = "phux")]
pub use phux::ids::{block_id, parse_block, session_id};
#[cfg(feature = "phux")]
pub use rex::{CLIENT_METHODS, default_socket};
#[cfg(feature = "line2")]
pub use two::BlocksHost;

/// The revision of the `rex` API this crate implements.
///
/// A plugin manifest's
/// `rex_api` names the revision its Lua needs; phux refuses a plugin that
/// needs a newer one (`phux_config::plugin::CURRENT_REX_API`, the same
/// number, is where that is checked).
pub const API_REVISION: u32 = 1;

pub use runtime::{
    ActionInfo, BindingInfo, Budget, Diagnostic, Exceeded, Kind, Mode, Options, RunError, Runtime,
    ScriptEnd,
};

#[cfg(all(test, feature = "phux"))]
mod api_revision_tests {
    #[test]
    fn the_manifest_gate_checks_the_revision_this_crate_implements() {
        assert_eq!(super::API_REVISION, phux_config::plugin::CURRENT_REX_API);
    }
}
