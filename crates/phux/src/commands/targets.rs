//! Selector parsing and the shared single-pane resolver behind every
//! verb that addresses one pane.

pub(crate) const SESSION_NAME_REMEDY: &str = "pick a non-empty name of at most 256 bytes, without \
    control characters, `:`, `/@`, or a leading `@`, `#`, `%`, or `^`; `.` and `=` are reserved";
