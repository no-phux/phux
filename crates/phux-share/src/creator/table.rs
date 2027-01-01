//! The names of the files, as a Markdown table that also reads well as text.

use phux_resource::creator::words;

/// The most files that are shown.
const MOST_SHOWN: usize = 500;
/// A name that is longer does not move the sizes of all others.
const WIDEST: usize = 60;

/// A usual name stays as it is, so that it can be copied from the text too. Any
/// other goes through [`words`], as strangers choose the names.
fn shown(name: &str) -> String {
    if is_usual(name) {
        name.to_owned()
    } else {
        words(name)
    }
}

/// Whether Markdown and a terminal read `name` as nothing but itself. `_` is a
/// mark at the edge of a word, and `www.` begins a link.
fn is_usual(name: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || " ./-_+=,'()".contains(c);
    let at_edge = |word: &str| word.starts_with('_') || word.ends_with('_');
    let words = || name.split(|c: char| !c.is_alphanumeric() && c != '_');
    name.chars().all(plain)
        && name.trim() == name
        && !name.contains("  ")
        && !words().any(at_edge)
        && !name.to_lowercase().contains("www.")
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KiB", bytes.div_ceil(1024)),
        _ => format!("{} MiB", bytes.div_ceil(1_048_576)),
    }
}

/// Of some files, with their sizes in bytes. Anybody may have chosen the names.
pub(super) fn table<'a>(files: impl ExactSizeIterator<Item = (&'a str, u64)>) -> String {
    let more = files.len().saturating_sub(MOST_SHOWN);
    let files = files.take(MOST_SHOWN);
    let rows: Vec<_> = files
        .map(|(name, bytes)| (shown(name), size(bytes)))
        .collect();
    if rows.is_empty() {
        return "no files yet\n".to_owned();
    }
    let names = rows.iter().map(|(name, _)| name.chars().count());
    let name_width = names.max().unwrap_or(0).clamp(4, WIDEST);
    let sizes = rows.iter().map(|(_, size)| size.len());
    let size_width = sizes.max().unwrap_or(0).max(4);
    let row = |name: &str, size: &str| format!("| {name:<name_width$} | {size:>size_width$} |\n");
    let line = row(
        &format!(":{}", "-".repeat(name_width - 1)),
        &format!("{}:", "-".repeat(size_width - 1)),
    );
    let mut text = row("Name", "Size") + &line;
    text.extend(rows.iter().map(|(name, size)| row(name, size)));
    if more > 0 {
        text.extend(["\nand ", &more.to_string(), " more\n"]);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{shown, table};

    #[test]
    fn sizes_are_below_each_other() {
        let files = [("a.md", 6), ("sub/numbers.csv", 19_000)];
        assert_eq!(
            table(files.into_iter()),
            "| Name            |   Size |\n\
             | :-------------- | -----: |\n\
             | a.md            |    6 B |\n\
             | sub/numbers.csv | 19 KiB |\n"
        );
        assert_eq!(table([].into_iter()), "no files yet\n");
    }

    #[test]
    fn a_name_stays_in_its_cell_and_is_never_a_link() {
        let name = "a`|[x](phux:do/go)\n\u{202e}<b>";
        let text = table([(name, 1)].into_iter());
        let row = text.lines().nth(2).unwrap_or_default();
        assert_eq!(text.lines().count(), 3, "{text}");
        let cell = r"| a\`\|\[x\]\(phux\:do\/go\) \<b\> |";
        assert!(row.starts_with(cell), "{text}");
    }

    #[test]
    fn only_a_name_that_would_be_read_as_more_is_changed() {
        for usual in [
            "my_notes-2.md",
            "Zoë/plan (1).md",
            "c++/a=b.txt",
            "it's, so.md",
        ] {
            assert_eq!(shown(usual), usual);
        }
        for (name, plain) in [
            ("__init__.py", r"\_\_init\_\_\.py"),
            ("a_ b.md", r"a\_ b\.md"),
            ("www.evil.com", r"www\.evil\.com"),
            ("x/WWW.evil.com", r"x\/WWW\.evil\.com"),
            ("me@evil.com", r"me\@evil\.com"),
            ("https:evil", r"https\:evil"),
            ("*a*", r"\*a\*"),
            ("&lt;", r"\&lt;"),
            ("a\u{1b}[31m", r"a \[31m"),
            ("a\u{202e}b", "ab"),
        ] {
            assert_eq!(shown(name), plain, "{name:?}");
        }
    }

    #[test]
    fn what_is_left_out_is_said() {
        let text = table(vec![("a", 1); 502].into_iter());
        assert!(text.ends_with("|\n\nand 2 more\n"));
    }
}
