use super::*;
use crate::runtime::apps::terminal::test_support::seeded_terminal;
use crate::runtime::test_support::local;
use phux_protocol::ids::ResourceId;

fn query(text: &str, panes: u32) -> SearchQuery {
    SearchQuery {
        panes: (0..panes).map(ResourceId::local).collect(),
        text: text.to_owned(),
        exact: false,
        each: u16::MAX,
        limit: u16::MAX,
        after: None,
    }
}

fn running(cols: u16, rows: u16, typed: &str) -> TerminalHandle {
    let bundle = seeded_terminal(cols, rows, typed.as_bytes());
    tokio::task::spawn_local(bundle.actor.run());
    phux_terminal_api::actor::TerminalResource::terminal(&bundle.handle)
        .expect("a terminal")
        .clone()
}

/// Answers of three hits each, put together, are every line once, newest
/// first, however the blocks fall; a pane that is gone is left out.
#[tokio::test]
async fn answers_put_together_miss_nothing_and_repeat_nothing() {
    use std::fmt::Write as _;
    local(async {
        let mut typed = String::new();
        for n in 0..700 {
            let _ = write!(typed, "\r\nN\u{c9}EDLE {n} and one more n\u{e9}edle");
        }
        let panes = [
            Some(running(20, 5, &typed)),
            None,
            Some(running(20, 5, "x\r\nn\u{e9}edle")),
        ];
        let mut query = query("n\u{e9}edle", 3);
        query.limit = 3;
        let mut seen = Vec::new();
        loop {
            let page = page(&query, |place| panes[place].clone()).await;
            assert!(page.hits.len() <= 3);
            seen.extend(page.hits);
            query.after = page.next;
            if page.next.is_none() {
                break;
            }
        }
        assert_eq!(seen.len(), 701);
        assert_eq!((seen[700].pane, seen[700].up), (2, 3));
        for (back, hit) in seen[..700].iter().enumerate() {
            let n = 699 - back;
            assert!(
                hit.text.starts_with(&format!("N\u{c9}EDLE {n} and")),
                "{hit:?}"
            );
            assert_eq!((hit.pane, hit.at, hit.count), (0, 0, 2));
            // Every line takes two rows.
            assert_eq!(hit.up as usize, back * 2 + 1);
        }
    })
    .await;
}

#[test]
fn a_long_line_is_cut_around_its_first_match() {
    let text = format!(
        "{}needle{}needle\n",
        "\u{4f60}".repeat(400),
        "\u{4f60}".repeat(400)
    );
    let block = TextBlock {
        starts: vec![0],
        rows: 1,
        up: 0,
        text,
    };
    let mut hits = Vec::new();
    assert_eq!(look(&block, "needle", false, (0, 9), &mut hits), 1);
    let hit = &hits[0];
    assert!(hit.text.len() <= MAX_SEARCH_LINE);
    assert!(hit.text[usize::from(hit.at)..].starts_with("needle\u{4f60}"));
    assert!(hit.at > 0);
    assert_eq!(hit.count, 2);
    // A match as long as the cut is whole in it.
    let needle = "a".repeat(MAX_SEARCH_LINE);
    let line = format!("\u{4f60}{needle}\u{4f60}");
    assert_eq!(&line[cut(&line, 3, needle.len())], needle);
}
