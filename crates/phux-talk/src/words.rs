//! Text of others, made safe and short.

/// Takes terminal escape sequences and control characters out of text that
/// comes in pieces. Newlines and tabs stay.
#[derive(Debug, Default)]
pub(crate) struct Cleaner(At);

#[derive(Debug, Default, Clone, Copy)]
enum At {
    #[default]
    Text,
    /// Behind an escape character.
    Escape,
    /// In a control sequence, up to its final byte.
    Control,
    /// In a string for the terminal, as a title. One line at most.
    Title,
}

impl Cleaner {
    /// What stays of the next piece.
    pub(crate) fn push(&mut self, piece: &str) -> String {
        piece.chars().filter(|ch| self.keeps(*ch)).collect()
    }

    const fn keeps(&mut self, ch: char) -> bool {
        self.0 = match (self.0, ch) {
            (_, '\u{1b}') => At::Escape,
            (At::Escape, '[') | (At::Control, ' '..='?') => At::Control,
            (At::Escape, ']' | 'P' | 'X' | '^' | '_') => At::Title,
            (At::Escape, ' '..='~') | (At::Control, '@'..='~') | (At::Title, '\u{7}') => {
                self.0 = At::Text;
                return false;
            }
            (At::Title, ch) if ch != '\n' => At::Title,
            _ => {
                self.0 = At::Text;
                return ch == '\n' || ch == '\t' || !ch.is_control();
            }
        };
        false
    }
}

/// `text` without escape sequences and control characters.
pub(crate) fn clean(text: &str) -> String {
    Cleaner::default().push(text)
}

/// Cut `text` to `most` bytes, and say whether it was longer.
pub(crate) fn clip(text: &mut String, most: usize) -> bool {
    let longer = text.len() > most;
    if longer {
        text.truncate(text.floor_char_boundary(most));
    }
    longer
}

/// Cut `text` to its last `most` bytes, and say whether it was longer.
pub(crate) fn clip_front(text: &mut String, most: usize) -> bool {
    let from = text.len().saturating_sub(most);
    text.drain(..text.ceil_char_boundary(from));
    from > 0
}

/// `text` clean, in one line and at most `most` bytes.
pub(crate) fn one_line(text: &str, most: usize) -> String {
    let mut line = String::new();
    for word in clean(text).split_whitespace() {
        if line.len() > most {
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    clip(&mut line, most);
    line
}

/// How many bytes clean `text` takes in JSON, without its quotes.
pub(crate) fn written(text: &str) -> usize {
    let escaped = |byte: &u8| matches!(byte, b'"' | b'\\' | b'\n' | b'\t');
    text.len() + text.bytes().filter(|byte| escaped(byte)).count()
}

/// How much of `news`, in whole pieces, `text` ends with: that many of them it
/// has already.
pub(crate) fn overlap(text: &str, news: &[String]) -> usize {
    let has = |count: &usize| {
        let mut rest = text;
        news.iter().take(*count).rev().all(|piece| {
            let before = rest.strip_suffix(piece.as_str());
            rest = before.unwrap_or_default();
            before.is_some()
        })
    };
    (0..=news.len()).rev().find(has).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tested;

    #[test]
    fn a_terminal_gets_nothing_to_do() {
        let text = "a\x1b[1;31mred\x1b[0m\x1b]0;title\x07b\x1b]8;;x\x1b\\c\x1b(\u{9b}d\r\n\te\x7f";
        assert_eq!(clean(text), "aredbcd\n\te");
        assert_eq!(clean("\x1b]0;never ends\nmore"), "\nmore");
        assert_eq!(clean("\x1b[3\nmore"), "\nmore");
    }

    /// Wherever a piece ends, the same stays.
    #[test]
    fn pieces_are_cleaned_as_the_whole_is() {
        let text = "a\x1b[1;31mré\x1b]0;t\x1b\\d\x1b[0m!";
        for at in (0..text.len()).filter(|at| text.is_char_boundary(*at)) {
            let (left, right) = text.split_at(at);
            let mut cleaner = Cleaner::default();
            let both = cleaner.push(left) + &cleaner.push(right);
            assert_eq!(both, "aréd!", "{at}");
        }
    }

    #[test]
    fn cuts_are_made_between_characters() {
        let mut text = "aéé".to_owned();
        assert!(clip(&mut text, 4) && text == "aé");
        assert!(!clip(&mut text, 3) && text == "aé");
        let mut text = "ééa".to_owned();
        assert!(clip_front(&mut text, 4) && text == "éa");
        assert!(!clip_front(&mut text, 3) && text == "éa");
        assert_eq!(one_line(" a\n\tb  \x1b[1mcé ", 5), "a b c");
        assert_eq!(one_line(" \n ", 5), "");
    }

    #[test]
    fn the_size_in_json_is_known() -> Tested {
        let text = "a\"\\\n\té";
        let json = serde_json::to_string(text)?;
        assert_eq!(written(text), json.len() - 2);
        Ok(())
    }

    #[test]
    fn what_was_there_is_found() {
        let news = |pieces: &[&str]| pieces.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        assert_eq!(overlap("one two", &news(&["one", " two", " three"])), 2);
        assert_eq!(overlap("zero one", &news(&[" one", " two"])), 1);
        assert_eq!(overlap("zero", &news(&[" one"])), 0);
        assert_eq!(overlap("", &news(&["a"])), 0);
        assert_eq!(overlap("a", &[]), 0);
    }
}
