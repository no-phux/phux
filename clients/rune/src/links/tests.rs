use super::*;

fn line(rows: &[&str]) -> Vec<(char, u16, u16)> {
    rows.iter()
        .enumerate()
        .flat_map(|(r, text)| {
            text.chars()
                .enumerate()
                .map(move |(c, ch)| (ch, u16::try_from(r).unwrap(), u16::try_from(c).unwrap()))
        })
        .collect()
}

/// `accept` for a directory holding `names`.
fn holding<'a>(names: &'a [&'a str]) -> impl Fn(&str) -> Option<String> + 'a {
    |text: &str| {
        let text = text.trim_matches(wrapping);
        names.contains(&text).then(|| text.to_owned())
    }
}

#[test]
fn a_bare_name_is_the_file_it_names() {
    let cells = line(&["Cargo.toml  README.md  src"]);
    let names = ["Cargo.toml", "README.md", "src"];
    let (link, found) = path_in(&cells, 0, 14, holding(&names)).expect("a file");
    assert_eq!(found, "README.md");
    assert_eq!(link.spans, vec![(0, 12, 21)]);
    assert_eq!(path_in(&cells, 0, 11, holding(&names)), None, "a gap");
    assert_eq!(path_in(&cells, 0, 0, holding(&[])), None, "no such file");
}

#[test]
fn a_name_with_spaces_joins_the_words_around_it() {
    let cells = line(&["My Notes final.txt  b.txt  'Read Me.md'"]);
    let names = ["My Notes final.txt", "final.txt", "b.txt", "Read Me.md"];
    for col in [0, 4, 10] {
        let (link, found) = path_in(&cells, 0, col, holding(&names)).expect("the file");
        assert_eq!(found, "My Notes final.txt", "from column {col}");
        assert_eq!(link.url, "My Notes final.txt");
        assert_eq!(link.spans, vec![(0, 0, 18)]);
    }
    let b = path_in(&cells, 0, 21, holding(&names)).expect("b.txt");
    assert_eq!(b.1, "b.txt", "two spaces are a column gap, not a name");
    let quoted = path_in(&cells, 0, 29, holding(&names)).expect("quoted");
    assert_eq!(quoted.0.url, "Read Me.md");
    assert_eq!(quoted.0.spans, vec![(0, 28, 38)], "the quotes stay out");
}

#[test]
fn finds_the_url_under_the_pointer() {
    let cells = line(&["see https://phux.sh/docs for more"]);
    let link = find(&cells, 0, 10).expect("a link");
    assert_eq!(link.url, "https://phux.sh/docs");
    assert_eq!(link.spans, vec![(0, 4, 24)]);
    assert_eq!(find(&cells, 0, 2), None);
    assert_eq!(find(&cells, 0, 26), None);
}

#[test]
fn trims_punctuation_and_unbalanced_brackets() {
    let cells = line(&["(see https://en.wikipedia.org/wiki/Rust_(language))."]);
    let link = find(&cells, 0, 8).expect("a link");
    assert_eq!(link.url, "https://en.wikipedia.org/wiki/Rust_(language)");
    let cells = line(&["go to https://phux.sh, then"]);
    assert_eq!(find(&cells, 0, 8).expect("a link").url, "https://phux.sh");
}

#[test]
fn follows_a_url_across_a_soft_wrap() {
    let cells = line(&["x https://github.com/no-ph", "ux/phux/pull/1 done"]);
    let link = find(&cells, 1, 3).expect("a link");
    assert_eq!(link.url, "https://github.com/no-phux/phux/pull/1");
    assert_eq!(link.spans, vec![(0, 2, 26), (1, 0, 14)]);
}

/// A frame of `cols`-wide rows, the cells of `link_cols` in row 0
/// carrying an OSC 8 URI.
fn frame(rows: &[&str], cols: u16, link: Option<&(&str, std::ops::Range<u16>)>) -> GridFrame {
    use phux_client_core::grid::{Cell, GridBuffer, GridDamage};
    use phux_client_runtime::publication::{Cursor, FrameColors, Scrollbar};
    let mut buffer = GridBuffer::default();
    let uri = link.as_ref().map(|(uri, _)| {
        buffer.utf8.extend_from_slice(uri.as_bytes());
        (0u32, u32::try_from(uri.len()).unwrap())
    });
    for (r, text) in rows.iter().enumerate() {
        let last = text.chars().count() >= usize::from(cols);
        buffer.row_wrapped.push(last && r + 1 < rows.len());
        let chars: Vec<char> = text.chars().collect();
        for c in 0..cols {
            let mut cell = Cell::default();
            if let Some(ch) = chars.get(usize::from(c)).filter(|ch| **ch != ' ') {
                cell.utf8_offset = u32::try_from(buffer.utf8.len()).unwrap();
                cell.utf8_len = u16::try_from(ch.len_utf8()).unwrap();
                buffer.utf8.extend_from_slice(ch.to_string().as_bytes());
            }
            if let (Some((offset, len)), Some((_, range))) = (uri, &link)
                && r == 0
                && range.contains(&c)
            {
                cell.flags |= CELL_HYPERLINK;
                cell.hyperlink_offset = offset;
                cell.hyperlink_len = len;
            }
            buffer.cells.push(cell);
        }
    }
    GridFrame {
        terminal_id: phux_protocol::ids::ResourceId::local(1),
        generation: 1,
        stream_id: 0,
        bootstrap_id: 0,
        last_seq: 0,
        cols,
        rows: u16::try_from(rows.len()).unwrap(),
        cursor: Cursor::default(),
        scrollbar: Scrollbar::default(),
        scrolled: 0,
        colors: FrameColors::default(),
        images: Vec::new(),
        damage: GridDamage::default(),
        buffer,
    }
}

#[test]
fn reads_wrapped_urls_off_a_frame() {
    let f = frame(&["open https://phux.sh/do", "cs now", "next"], 23, None);
    let link = at(&f, 1, 1).expect("a link on the wrapped half");
    assert_eq!(link.url, "https://phux.sh/docs");
    assert_eq!(link.spans, vec![(0, 5, 23), (1, 0, 2)]);
    assert_eq!(at(&f, 1, 2), None);
}

#[test]
fn osc8_hyperlinks_win_over_their_text() {
    let f = frame(
        &["click here please"],
        20,
        Some(&("https://phux.sh/x", 6..10)),
    );
    let link = at(&f, 7, 0).expect("an OSC 8 link");
    assert_eq!(link.url, "https://phux.sh/x");
    assert_eq!(link.spans, vec![(0, 6, 10)]);
    assert_eq!(at(&f, 2, 0), None);
    let unsafe_link = frame(&["run"], 5, Some(&("javascript:x", 0..3)));
    assert_eq!(at(&unsafe_link, 1, 0), None);
}

#[test]
fn a_wrapped_path_is_one_word_without_its_punctuation() {
    let f = frame(
        &["error at (src/very/lo", "ng/file.rs:120:7). next"],
        21,
        None,
    );
    let link = word_at(&f, 2, 1).expect("a word");
    assert_eq!(link.url, "src/very/long/file.rs:120:7");
    assert_eq!(link.spans, vec![(0, 10, 21), (1, 0, 16)]);
    assert_eq!(word_at(&f, 6, 0).expect("a word").url, "at");
    assert_eq!(word_at(&f, 5, 0), None, "a space");
}

#[test]
fn a_hard_line_at_the_margin_does_not_join_the_next_row() {
    let mut f = frame(&["see https://phux.sh/do", "cs is unrelated"], 22, None);
    f.buffer.row_wrapped = vec![false, false];
    assert_eq!(at(&f, 6, 0).expect("a link").url, "https://phux.sh/do");
    assert_eq!(at(&f, 1, 1), None);
    f.buffer.row_wrapped = vec![true, false];
    assert_eq!(at(&f, 1, 1).expect("a link").url, "https://phux.sh/docs");
}

#[test]
fn a_row_start_is_a_word_boundary() {
    let cells = line(&["full width text ending in letters", "https://phux.sh next"]);
    assert_eq!(find(&cells, 1, 3).expect("a link").url, "https://phux.sh");
}

#[test]
fn only_known_schemes_open() {
    assert!(openable("https://phux.sh"));
    assert!(openable("MAILTO:a@b.c"));
    assert!(openable("ssh://box") && openable("ftp://box/x"));
    assert!(openable("file:///tmp/notes.txt"));
    assert!(!openable("https://"));
    assert!(!openable("javascript:alert(1)"));
    assert!(!openable("x-man-page://ls"));
    let cells = line(&["notahttps://x.y"]);
    assert_eq!(find(&cells, 0, 8), None);
}

#[cfg(unix)]
fn outcome(opener: &str) -> Result<String, std::sync::mpsc::RecvTimeoutError> {
    let (sender, receiver) = std::sync::mpsc::channel();
    open_with(opener, "ssh://box", move |why| {
        let _ = sender.send(why);
    })
    .expect("the opener starts");
    receiver.recv_timeout(std::time::Duration::from_secs(5))
}

#[cfg(unix)]
#[test]
fn an_opener_that_fails_is_reported_and_one_that_works_is_not() {
    use std::sync::mpsc::RecvTimeoutError::Disconnected;
    let why = outcome("false").expect("a failure");
    assert!(why.starts_with("Couldn't open ssh://box: "), "{why}");
    // Success drops the sender unused, once the child has been waited on.
    assert_eq!(outcome("true"), Err(Disconnected));
}
