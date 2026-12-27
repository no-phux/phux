//! Organization commands (ADR-0161, `docs/organization.md`). Mutations
//! commit through the organization store and answer `Ok` with a
//! [`Committed`] receipt, `Accepted` when effects follow as events, or
//! `Refused` (only these commands ever get `Refused` or `Accepted`, R08).
//! Effects start after the commit and report real outcomes as
//! `ActivationChanged`. A live termination starts under the commit lock
//! using the cascade checked before persistence.

#[cfg(doc)]
use phux_protocol::wire::frame::Committed;

mod answer;
pub(crate) mod effects;
pub(crate) mod launch_admission;
mod process;
mod read;
mod translate;

#[cfg(test)]
mod tests;
