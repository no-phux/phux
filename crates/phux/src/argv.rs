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
    ARGV.get_or_init(|| given(std::env::args_os().collect(), std::io::stdin().lock()))
}

/// Whether the words came on standard input.
pub(crate) fn is_on_stdin() -> bool {
    std::env::args_os().skip(1).eq([ON_STDIN])
}

/// Without a word to read, [`ON_STDIN`] stays, which is no command: `phux`
/// alone would open a session.
fn given(argv: Vec<OsString>, from: impl BufRead) -> Vec<OsString> {
    let [program, word] = argv.as_slice() else {
        return argv;
    };
    if word != ON_STDIN {
        return argv;
    }
    let Some(words) = read_words(from) else {
        return argv;
    };
    std::iter::once(program.clone()).chain(words).collect()
}

fn read_words(from: impl BufRead) -> Option<Vec<OsString>> {
    let mut line = Vec::new();
    from.take(LIMIT).read_until(b'\n', &mut line).ok()?;
    let words: Vec<String> = serde_json::from_slice(&line).ok()?;
    (!words.is_empty()).then(|| words.into_iter().map(OsString::from).collect())
}

#[cfg(test)]
mod tests {
    use super::{ON_STDIN, OsString, given};

    fn argv(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn one_line_is_the_words_and_the_rest_is_left() {
        let mut from: &[u8] = b"[\"paste\",\"a\\nb\"]\nrest";
        let words = given(argv(&["phux", ON_STDIN]), &mut from);
        assert_eq!(words, argv(&["phux", "paste", "a\nb"]));
        assert_eq!(from, b"rest");
    }

    #[test]
    fn what_is_no_line_of_words_is_no_command() {
        for from in ["", "\n", "[]\n", "paste\n", "[1]\n"] {
            let word = argv(&["phux", ON_STDIN]);
            assert_eq!(given(word.clone(), from.as_bytes()), word, "{from}");
        }
        let more = argv(&["phux", ON_STDIN, "x"]);
        assert_eq!(given(more.clone(), &b"[\"ls\"]\n"[..]), more);
    }
}
