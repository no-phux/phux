//! Layouts, locks, and what leaves a session.
//!
//! In 1.x a child is a record like any other. It stays when its parent is
//! removed, and may be listed in another session. In the model it goes where
//! its parent goes, so before a parent goes for good its children are freed.
