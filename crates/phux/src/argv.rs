//! The command line of this process.

use std::ffi::OsString;
use std::io::BufRead;
use std::sync::OnceLock;

use phux_mcp::words::{LIMIT, ON_STDIN};

/// The program and its words. `phux mcp` starts it with [`ON_STDIN`] alone and
/// gives the words as one line of JSON on standard input, for everybody can
/// read the arguments of a process. What follows the line is the verb's.
pub(crate) fn argv() -> &'static [OsString] {
    static ARGV: OnceLock<Vec<OsString>> = OnceLock::new();
    ARGV.get_or_init(|| {
        let given: Vec<OsString> = std::env::args_os().collect();
        match given.as_slice() {
            [program, word] if word == ON_STDIN => {
                let words = read_words(std::io::stdin().lock()).unwrap_or_default();
                std::iter::once(program.clone()).chain(words).collect()
            }
            _ => given,
        }
    })
}

fn read_words(from: impl BufRead) -> Option<Vec<OsString>> {
    let mut line = Vec::new();
    from.take(LIMIT).read_until(b'\n', &mut line).ok()?;
    let words: Vec<String> = serde_json::from_slice(&line).ok()?;
    Some(words.into_iter().map(OsString::from).collect())
}

#[cfg(test)]
mod tests {
    use super::read_words;

    #[test]
    fn one_line_is_the_words_and_the_rest_is_left() {
        let mut from: &[u8] = b"[\"paste\",\"a\\nb\"]\nrest";
        let words = read_words(&mut from).unwrap();
        assert_eq!(words, ["paste", "a\nb"]);
        assert_eq!(from, b"rest");
        assert_eq!(read_words(&b"paste"[..]), None);
    }
}
