//! The 2.0 block model kept in step with this server's 1.x records.
//!
//! 1.x stays in charge: it has answered and stored a request before anything
//! here sees it. [`Kept::follow`] then does the same to the model, by asking
//! it for the same thing in its own words ([`translate`]), and checks that
//! both ended up the same ([`agree`]). A difference is never visible to a
//! client: the model is read again from what 1.x has ([`take`]), and the
//! caller logs it.
//!
//! Following costs what the request touches. Reading everything costs as much
//! as there is, so it is rare: when the model differs, and then only so often.
//! After that, or when the 1.x records make no model, there is none until the
//! next start or upgrade, and [`Kept::model`] says so.

mod agree;
mod describe;
mod given;
mod take;
#[cfg(test)]
mod tests;
mod translate;

pub(crate) use take::give_tags;
pub(crate) use take::tab_key;
pub(crate) use take::{block_key, take};
