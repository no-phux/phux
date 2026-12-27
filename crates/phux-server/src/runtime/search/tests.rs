use super::*;
use crate::test_support::block_on_local;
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
