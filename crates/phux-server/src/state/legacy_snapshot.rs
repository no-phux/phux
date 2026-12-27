//! The legacy `ATTACHED` / `GET_STATE` snapshot (R06): windows synthesized
//! from the windowless model for clients that still read them.
//!
//! Each session with at least one live Terminal reports exactly one window,
//! named `window-0`, whose wire id is interned from the session handle (so
//! it is stable across calls and carried through an upgrade) and whose panes
//! are the session's live Terminal members in membership order. An empty
//! session reports no window. `keep_empty` equals `lifetime == Persistent`.
//! A Terminal is listed while its engine is live or its activation is
//! current; a record whose execution ended with no engine left (ended by a
//! restart, awaiting `restore`) is not, since a legacy client could do
//! nothing with it. The designated Intake is listed only while it holds such
//! a Terminal: older clients know nothing of it.
