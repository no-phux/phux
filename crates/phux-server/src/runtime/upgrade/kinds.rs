//! Carrying every kind across a graceful upgrade (ADR-0032) through its app:
//! each app cuts and writes its part of the blob, then rebuilds it on resume.
//! The blob is a frozen format, so an app writes only fields its kind owns.

pub(crate) mod agent_session;
pub(crate) mod document;
pub(crate) mod terminal;

#[cfg(test)]
mod tests;
