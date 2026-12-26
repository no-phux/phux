//! Which names a session can have.
//!
//! Every frontend that creates or renames one judges the new name here, and so
//! does the server, for those that do not.

/// Longest session name, in UTF-8 bytes: the `name` bound of the
/// organization commands (`docs/protocol.md`) and of a session record
/// (`docs/organization.md`).
pub const MAX_SESSION_NAME_BYTES: usize = 256;

/// Why a session name cannot be used.
///
/// The server would refuse it (too long, or a control character), or the
/// selector grammar every CLI verb, hook, and keybinding resolves
/// (`docs/concepts.md#targets`) would read it as something other
/// than this session, or as nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionNameError {
    /// Empty or only whitespace.
    #[error("a session name cannot be empty")]
    Empty,
    /// Longer than [`MAX_SESSION_NAME_BYTES`].
    #[error("a session name cannot be longer than {MAX_SESSION_NAME_BYTES} bytes")]
    TooLong,
    /// Contains a control character (`char::is_control`), NUL included.
    #[error("a session name cannot contain a control character")]
    ControlCharacter,
    /// `.` (the focused pane) or `=` (the previous pane).
    #[error("{0:?} is a reserved selector")]
    Reserved(String),
    /// Starts with `@` (a pane id), `#` (a tag), `%` (an agent), or `^` (a
    /// record key).
    #[error("a session name cannot start with `{0}`, which marks a pane id, tag, agent, or key")]
    LeadingSigil(char),
    /// Contains `:`, which separates the session from a window.
    #[error("a session name cannot contain `:`, which separates the session from a window")]
    Colon,
    /// Contains `/@`, which names a satellite pane.
    #[error("a session name cannot contain `/@`, which names a pane on another host")]
    SatelliteId,
}

/// Accept `name` only when the server would store it as given: non-blank, at
/// most [`MAX_SESSION_NAME_BYTES`], and free of control characters.
///
/// This is the part of [`check_session_name`] that does not depend on the
/// selector grammar. Use it for a name that already exists, such as the
/// current name of a session being renamed or a name the server reported;
/// use [`check_session_name`] for a name about to be created or assigned.
///
/// # Errors
///
/// The first [`SessionNameError`] the name trips.
pub fn check_session_name_text(name: &str) -> Result<(), SessionNameError> {
    if name.trim().is_empty() {
        return Err(SessionNameError::Empty);
    }
    if name.len() > MAX_SESSION_NAME_BYTES {
        return Err(SessionNameError::TooLong);
    }
    if name.chars().any(char::is_control) {
        return Err(SessionNameError::ControlCharacter);
    }
    Ok(())
}

/// Accept `name` only when the server would store it as given
/// (`check_session_name_text`) and the selector `name` would address this
/// session.
///
/// # Errors
///
/// The first [`SessionNameError`] the name trips.
pub fn check_session_name(name: &str) -> Result<(), SessionNameError> {
    check_session_name_text(name)?;
    check_is_no_selector(name)
}

/// Refuse a name that a command would read as something else than a session.
///
/// # Errors
///
/// The first [`SessionNameError`] the name trips.
pub fn check_is_no_selector(name: &str) -> Result<(), SessionNameError> {
    if name == "." || name == "=" {
        return Err(SessionNameError::Reserved(name.to_owned()));
    }
    if let Some(sigil) = name
        .chars()
        .next()
        .filter(|c| matches!(c, '@' | '#' | '%' | '^'))
    {
        return Err(SessionNameError::LeadingSigil(sigil));
    }
    if name.contains(':') {
        return Err(SessionNameError::Colon);
    }
    if name.contains("/@") {
        return Err(SessionNameError::SatelliteId);
    }
    Ok(())
}
