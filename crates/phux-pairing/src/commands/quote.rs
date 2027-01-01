//! Words for the shell of this computer, and of another one.

/// Quote one word for a POSIX shell, unconditionally (`'` becomes `'\''`).
///
/// No "looks safe" fast path: paths and native session ids may carry
/// spaces, `$(...)`, or `;`. [`shell_quote`] is the variant
/// that leaves an already-safe word bare.
#[must_use]
pub fn sh_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Quote `word` for a POSIX shell, leaving it bare when that is already
/// safe. A leading `~` stays unquoted so `--remote-phux ~/bin/phux` still
/// expands on the host.
#[must_use]
pub fn shell_quote(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "_-./:@%+=,~".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::shell_quote;

    #[test]
    fn a_safe_word_stays_bare_for_the_far_shell() {
        assert_eq!(shell_quote("phux"), "phux");
        assert_eq!(shell_quote("~/bin/phux"), "~/bin/phux");
        assert_eq!(shell_quote("/opt/my phux"), "'/opt/my phux'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }
}
