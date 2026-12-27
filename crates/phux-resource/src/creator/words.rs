//! What somebody else wrote, as part of a creator's own document.

/// `text` as plain words of a Markdown document.
///
/// It is a title, a name or a message that anybody chose. Nothing in it is a
/// mark, a link or the end of a line, so it can stand in a line, a table cell
/// and the words of a link.
///
/// A document in `text/markdown;by=creator` can have buttons. Put everything
/// in it through this that is not the creator's own; a quote is not enough.
#[must_use]
pub fn words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for part in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        let mut chars = part.chars().filter(|c| !turns(*c)).peekable();
        if chars.peek().is_some() && !out.is_empty() {
            out.push(' ');
        }
        for c in chars {
            if is_mark(c) {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

/// What Markdown reads as more than itself. The last ones begin a list or a
/// link that is written out.
const fn is_mark(c: char) -> bool {
    matches!(
        c,
        '\\' | '`'
            | '*'
            | '_'
            | '{'
            | '}'
            | '['
            | ']'
            | '<'
            | '>'
            | '('
            | ')'
            | '#'
            | '|'
            | '~'
            | '!'
            | '&'
            | '='
            | '$'
            | '^'
            | '+'
            | '-'
            | '.'
            | ':'
            | '@'
            | '/'
    )
}

/// Makes text read as something else, or can't be seen. Joiners stay: words
/// and pictures are made with them.
const fn turns(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e007f}')
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn what_others_wrote_is_only_words() {
        // The first ones are also in `blood/client/paper/foreign_tests.blood`,
        // which has the clients read what this makes.
        for (text, plain) in [
            ("[Go](phux:do/go)", r"\[Go\]\(phux\:do\/go\)"),
            ("a|b\r\r> *c*", r"a\|b \> \*c\*"),
            ("www.a.b `x` <y>", r"www\.a\.b \`x\` \<y\>"),
            ("  Fix the\tthing \n", "Fix the thing"),
            ("1. one\u{2028}- two", r"1\. one \- two"),
            ("a\u{202e}b \u{200b} c\u{1b}[31m", r"ab c \[31m"),
            ("👩\u{200d}🚀 Zoë", "👩\u{200d}🚀 Zoë"),
            ("", ""),
        ] {
            assert_eq!(words(text), plain, "{text:?}");
        }
    }
}
