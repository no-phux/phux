//! The names of the files, as a Markdown table that also reads well as text.

/// The most files that are shown.
const MOST_SHOWN: usize = 500;
/// A name that is longer does not move the sizes of all others.
const WIDEST: usize = 60;

/// Strangers choose the names, so each is code: nothing in it becomes a link.
/// What could end the code or the cell is shown as another character.
fn code(name: &str) -> String {
    let ends = |it: char| it.is_control() || matches!(it, '`' | '|');
    format!("`{}`", name.replace(ends, "\u{fffd}"))
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KiB", bytes.div_ceil(1024)),
        _ => format!("{} MiB", bytes.div_ceil(1_048_576)),
    }
}

/// Of some files, with their sizes in bytes.
pub(super) fn table<'a>(files: impl ExactSizeIterator<Item = (&'a str, u64)>) -> String {
    let more = files.len().saturating_sub(MOST_SHOWN);
    let files = files.take(MOST_SHOWN);
    let rows: Vec<_> = files
        .map(|(name, bytes)| (code(name), size(bytes)))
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
    use super::table;

    #[test]
    fn sizes_are_below_each_other() {
        let files = [("a.md", 6), ("sub/numbers.csv", 19_000)];
        assert_eq!(
            table(files.into_iter()),
            "| Name              |   Size |\n\
             | :---------------- | -----: |\n\
             | `a.md`            |    6 B |\n\
             | `sub/numbers.csv` | 19 KiB |\n"
        );
        assert_eq!(table([].into_iter()), "no files yet\n");
    }

    #[test]
    fn a_name_stays_in_its_cell_and_is_never_a_link() {
        let name = "a`|[x](https:evil)\n`<b>";
        let text = table([(name, 1)].into_iter());
        let row = text.lines().nth(2).unwrap_or_default();
        assert_eq!(text.lines().count(), 3, "{text}");
        assert_eq!(row.matches('`').count(), 2, "{text}");
        assert_eq!(row.matches('|').count(), 3, "{text}");
    }

    #[test]
    fn what_is_left_out_is_said() {
        let text = table(vec![("a", 1); 502].into_iter());
        assert!(text.ends_with("|\n\nand 2 more\n"));
    }
}
