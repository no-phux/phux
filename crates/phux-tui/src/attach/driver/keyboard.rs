//! The decoder of what the outer terminal types.
use phux_client::attach::input::StdinParser;

/// What kitty flags are in force. A terminal without them says nothing; one
/// that took phux's sends no ESC that is a key by itself, unless told to.
pub(super) const ASK_KITTY: &[u8] = b"\x1b[?u";

/// A decoder that allows for the way from the outer terminal to here.
pub(super) fn parser() -> StdinParser {
    StdinParser::new().over_link(is_over_ssh(|key| {
        std::env::var_os(key).is_some_and(|value| !value.is_empty())
    }))
}

/// Under tmux these can be from an older login. That costs an Escape a little
/// time or leaves it as it was.
fn is_over_ssh(set: impl Fn(&str) -> bool) -> bool {
    ["SSH_CONNECTION", "SSH_TTY"].into_iter().any(set)
}

#[cfg(test)]
mod tests {
    use super::is_over_ssh;

    #[test]
    fn either_ssh_variable_means_a_link() {
        assert!(is_over_ssh(|key| key == "SSH_CONNECTION"));
        assert!(is_over_ssh(|key| key == "SSH_TTY"));
        assert!(!is_over_ssh(|key| key == "TERM"));
    }
}
