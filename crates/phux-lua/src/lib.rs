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

#![deny(missing_docs)]
#![deny(unsafe_code)]

mod api;
pub mod args;
pub mod client;
mod exec;
pub mod host;
pub mod json;
pub mod keys;
mod phux;
mod runtime;
pub mod shim;
pub mod worker;

pub use host::{
    Answer, ApiError, Args, EventSink, Host, HostEvent, Level, Listen, Origin, PickItem, Prompt,
    PromptText, Scope,
};
pub use phux::ids::{block_id, parse_block, session_id};
pub use phux::{CLIENT_METHODS, PhuxHost, default_socket};
pub use runtime::{
    ActionInfo, BindingInfo, Diagnostic, Kind, Mode, Options, RunError, Runtime, ScriptEnd,
};
