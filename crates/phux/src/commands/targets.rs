//! Selector parsing and the shared single-pane resolver behind every
//! verb that addresses one pane.

use phux_client::selector::{AgentResolveError, Selector};

use crate::commands::json_err::{Refusal, codes};

/// Shared next-step hint for an invalid selector.
const SELECTOR_FORMS_REMEDY: &str = "selector forms: NAME, NAME:TAB, NAME:TAB.PANE, @ID, host/@ID, ^KEY, #TAG, %NAME, `.`; run `phux help targets`";

pub(crate) const SESSION_NAME_REMEDY: &str = "pick a non-empty name of at most 256 bytes, without \
    control characters, `:`, `/@`, or a leading `@`, `#`, `%`, or `^`; `.` and `=` are reserved";

/// [`parse_selector`] as a refusal: `invalid_selector`, exit 1.
pub(crate) fn parse_target(session: Option<&str>) -> Result<Selector, Refusal> {
    let Some(target) = session else {
        return Ok(Selector::Current);
    };
    phux_client::selector::parse(target).map_err(|err| {
        let message = format!("invalid target '{target}': {err}");
        let human = message.replace(char::is_control, " ");
        let hint = format!("{human}; see `phux help targets`");
        Refusal::new(
            codes::INVALID_SELECTOR,
            message,
            SELECTOR_FORMS_REMEDY,
            crate::exit_codes::EXIT_FAILURE,
        )
        .with_human(vec![hint])
    })
}

/// The refusal behind [`report_agent_resolve_error`].
pub(crate) fn agent_refusal(err: &AgentResolveError, keep_status: bool) -> Refusal {
    Refusal::new(
        err.code(),
        err.to_string(),
        err.remedy(),
        agent_resolve_exit(err, keep_status),
    )
}

/// [`AgentResolveError::exit_code`], except a partial index exits 1 under
/// `keep_status` (the shared single-pane resolver, ADR-0075 point 3).
pub(super) const fn agent_resolve_exit(err: &AgentResolveError, keep_status: bool) -> u8 {
    if keep_status && matches!(err, AgentResolveError::PartialIndex { .. }) {
        return crate::exit_codes::EXIT_FAILURE;
    }
    err.exit_code()
}
