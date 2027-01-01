//! Everything of phux that touches a network.
//!
//! Who may come in, how they prove it, where they come in, and the ways to
//! other computers. What runs here, and what a client may do with it, is the
//! server's. See the crate's README for how the two talk.

#![deny(missing_docs)]
#![deny(unsafe_code)]
#![allow(
    async_fn_in_trait,
    reason = "everything of a connection stays on one thread, here and in the server"
)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod asked;
pub mod atomic;
pub mod audit;
pub mod auth;
pub mod connector;
pub mod descriptors;
pub mod hub;
pub mod owner_dir;
pub mod pipe;
pub mod place;
pub mod policy;
pub mod process;
pub mod push;
pub mod runtime;
pub mod secure_file;
pub mod telemetry;
#[cfg(any(test, feature = "testing"))]
pub mod test_support;
pub mod transport;
pub mod uplink;
pub mod workload;
