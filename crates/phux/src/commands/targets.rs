//! Selector parsing and the shared single-pane resolver behind every
//! verb that addresses one pane.

use phux_client::selector::{AgentResolveError, Selector};

use crate::commands::json_err::{Refusal, codes};

pub(crate) const SESSION_NAME_REMEDY: &str = "pick a non-empty name of at most 256 bytes, without \
    control characters, `:`, `/@`, or a leading `@`, `#`, `%`, or `^`; `.` and `=` are reserved";
