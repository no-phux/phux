//! Delegated agent credentials (ADR-0163 §5).
//!
//! A launcher mints a credential an agent acts through: at most
//! `AGENT_VERBS`, on the launcher's session only, `on_behalf_of` the
//! launcher's human, for a bounded lifetime. Delegation only narrows: every
//! verb must be one the launcher holds on that whole session, so `SIGNAL`,
//! `TERMINATE`, `ORGANIZE` and `CREATE` are never delegated. `BIND` is: the
//! agent may attach, take a free input lease (never a human's), and report its
//! own state.
//!
//! The ledger lives only in memory and names its session by wire id: a hot
//! upgrade carries it, a cold restart (which renumbers sessions) revokes every
//! credential, and deleting a session revokes its credentials at once.
