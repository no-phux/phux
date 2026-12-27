//! The dispatch guard: [`enforce`] behind three entry points
//! (`docs/remote.md#who-can-do-what`).
//!
//! The classification is [`phux_protocol::kinds`]; this module resolves each
//! row's subject against state (side-effect-free) and checks the grant's
//! clauses. Absent and unauthorized targets are refused identically. A Group
//! here is a session; the opaque `GroupId(1)` resolves to the local host.

include!("enforce/dispatch.rs");
include!("enforce/subjects.rs");
include!("enforce/resolve.rs");
