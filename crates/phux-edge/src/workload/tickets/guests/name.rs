//! What a guest can be called.

use super::WorkloadError;

/// Longest name of a guest, in characters.
const MAX_NAME: usize = 40;

/// Names that phux itself says of somebody.
const TAKEN: [&str; 10] = [
    "owner", "you", "me", "phux", "system", "server", "agent", "admin", "root", "guest",
];

/// A name as others may read it: letters and digits, and a few signs between.
pub(super) fn checked(name: &str) -> Result<&str, WorkloadError> {
    // Letters by name, and nothing to be seen.
    const EMPTY: [char; 4] = ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'];
    let name = name.trim();
    let fits = |c: char| {
        (c.is_alphanumeric() && !EMPTY.contains(&c)) || matches!(c, ' ' | '-' | '_' | '.' | '\'')
    };
    let is_name = (1..=MAX_NAME).contains(&name.chars().count())
        && name.starts_with(char::is_alphanumeric)
        && name.chars().all(fits);
    if !is_name {
        return Err(WorkloadError::Guest(format!(
            "a guest's name is 1 to {MAX_NAME} letters, digits, spaces and - _ . '"
        )));
    }
    let said = name.to_lowercase();
    let is_agents = phux_agent_rules::identity::all().iter().any(|agent| {
        let words = [Some(&agent.kind), Some(&agent.label), agent.family.as_ref()];
        words
            .into_iter()
            .flatten()
            .any(|word| word.to_lowercase() == said)
    });
    let is_user = ["USER", "LOGNAME"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|user| user.to_lowercase() == said));
    if is_agents || is_user || TAKEN.contains(&said.as_str()) {
        return Err(WorkloadError::Guest(format!(
            "a guest can't be called {name}: phux says that of somebody else"
        )));
    }
    Ok(name)
}
