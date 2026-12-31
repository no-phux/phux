//! What is on another computer, as it is named from here.

use super::asked;
use crate::commands::json_err::CliError;

/// `id` as the command line takes it here, with the computer that was asked.
pub(crate) fn address(id: &phux_protocol::ids::ResourceId) -> String {
    as_written(&id.to_string())
}

/// Number `id` where this process's target is, as it is named from here: one
/// on another computer has no number here.
pub(crate) fn from_here(id: u32) -> phux_protocol::ids::ResourceId {
    use phux_protocol::ids::ResourceId;
    asked().map_or_else(
        || ResourceId::local(id),
        |computer| ResourceId::satellite(computer, id),
    )
}

/// `target` as it was written here: a verb gets it without its computer, and
/// without that it means something on this one.
pub(crate) fn as_written(target: &str) -> String {
    asked().map_or_else(
        || target.to_owned(),
        |computer| format!("{computer}/{target}"),
    )
}

/// `error` with the blocks in it as they are named from here, when it is about
/// another computer. The server there, and a verb that knows only a number,
/// say `@N`. What names the computer after it stays.
pub(crate) fn told_here(error: &CliError) -> Option<CliError> {
    let (computer, there) = (asked()?, on_there());
    let mut error = error.clone();
    for words in [&mut error.message, &mut error.remedy] {
        if !words.contains(&there) {
            *words = with_computer(words, &computer);
        }
    }
    Some(error)
}

/// Each `@N` in `words` becomes `computer/@N`, but not a part of a longer word.
pub(crate) fn with_computer(words: &str, computer: &str) -> String {
    let mut said = String::with_capacity(words.len());
    let mut before = ' ';
    for (at, one) in words.char_indices() {
        let is_word = before.is_alphanumeric() || "/._-".contains(before);
        let rest = words[at..].strip_prefix('@');
        if !is_word && rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
            said.push_str(computer);
            said.push('/');
        }
        said.push(one);
        before = one;
    }
    said
}

/// What an answer or a question about a pane says after it, when the pane is
/// on another computer.
pub(crate) fn on_there() -> String {
    asked().map_or_else(String::new, |computer| format!(" on '{computer}'"))
}

#[cfg(test)]
mod tests {
    use super::with_computer;

    #[test]
    fn a_number_from_there_gets_its_computer_once() {
        for (said, is) in [
            ("@3 may still be running", "box/@3 may still be running"),
            ("open `x @6 y`, not '@7'", "open `x box/@6 y`, not 'box/@7'"),
            ("`phux kill box/@3` ends it", "`phux kill box/@3` ends it"),
            ("me@10.0.0.1, @N and @", "me@10.0.0.1, @N and @"),
        ] {
            assert_eq!(with_computer(said, "box"), is);
        }
    }
}
