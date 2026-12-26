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
    match phux_terminal_api::actor::TerminalResource::terminal(&bundle.handle) {
        Ok(terminal) => terminal.clone(),
        Err(why) => panic!("{why}"),
    }
}

/// Answers of three hits each, put together, are every line once, newest
/// first, however the blocks fall. One that is gone is not told of, and one of a
/// kind without text is.
#[tokio::test(start_paused = true)]
async fn answers_put_together_miss_nothing_and_repeat_nothing() {
    use std::fmt::Write as _;
    local(async {
        let mut typed = String::new();
        for n in 0..700 {
            let _ = write!(typed, "\r\nN\u{c9}EDLE {n} and one more n\u{e9}edle");
        }
        let panes = [
            Some(Ok(running(20, 5, &typed))),
            None,
            Some(Err(SearchSkipReason::NoText)),
            Some(Ok(running(20, 5, "x\r\nn\u{e9}edle"))),
        ];
        let mut query = query("n\u{e9}edle", 4);
        query.limit = 3;
        let (mut seen, mut skipped) = (Vec::new(), Vec::new());
        loop {
            let page = page(&query, |place| panes[place].clone()).await;
            assert!(page.hits.len() <= 3);
            seen.extend(page.hits);
            skipped.extend(page.skipped);
            query.after = page.next;
            if page.next.is_none() {
                break;
            }
        }
        let why = SearchSkipReason::NoText;
        assert_eq!(skipped, [SearchSkip { pane: 2, why }]);
        assert_eq!(seen.len(), 701);
        assert_eq!((seen[700].pane, seen[700].up), (3, 3));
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

/// A resource that takes 10 ms to read a block of one line, without an end.
#[derive(Clone)]
struct Slow(&'static str);

impl Reads for Slow {
    async fn text(&self, up: u32, _then: u32) -> Result<Option<TextBlock>, SearchSkipReason> {
        tokio::time::advance(Duration::from_millis(10)).await;
        Ok(Some(TextBlock {
            text: format!("{}\n", self.0),
            starts: vec![0],
            up,
            last: 1,
        }))
    }
}

/// Whoever waits sees the first lines soon, and the rest in larger parts. What
/// finds nothing yet looks on.
#[tokio::test(start_paused = true)]
async fn the_first_answer_comes_soon() {
    let mut query = query("needle", 1);
    let rows = async |query: &_, text| page(query, |_| Some(Ok(Slow(text)))).await.rows;
    assert_eq!(rows(&query, "needle").await, 2);
    assert_eq!(rows(&query, "nothing").await, 10);
    query.after = Some(SearchAt::default());
    assert_eq!(rows(&query, "needle").await, 10);
}

/// A pane that takes a question and gives no answer, as while it starts a
/// client, holds up neither its own search nor another one, and both say so.
#[tokio::test(start_paused = true)]
async fn a_pane_that_does_not_answer_is_passed_over() {
    local(async {
        let (text, _unread) = tokio::sync::mpsc::channel(8);
        let panes = [
            TerminalHandle {
                text,
                ..running(20, 5, "needle")
            },
            running(20, 5, "needle"),
        ];
        let query = query("needle", 2);
        let one = || page(&query, |place| Some(Ok(panes[place].clone())));
        let found = futures_util::future::join_all([one(), one()]).await;
        for mut page in found {
            let mut hits = std::mem::take(&mut page.hits);
            let skipped = page.skipped.clone();
            if let Some(at) = page.next {
                let mut on = query.clone();
                on.after = Some(at);
                hits.extend(
                    super::page(&on, |place| Some(Ok(panes[place].clone())))
                        .await
                        .hits,
                );
            }
            let why = SearchSkipReason::Silent;
            assert_eq!(skipped, [SearchSkip { pane: 0, why }]);
            assert_eq!(hits.iter().map(|hit| hit.pane).collect::<Vec<_>>(), [1]);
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
        last: 1,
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
