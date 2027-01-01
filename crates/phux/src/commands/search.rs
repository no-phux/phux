//! `phux search PATTERN`: find text across every pane this caller may read
//! ([`phux_client::search`]).

use std::process::ExitCode;

use phux_client::search::Hit;

/// Print the hits, and exit as `grep` does.
pub(crate) fn print(json: bool, hits: &[Hit]) -> ExitCode {
    let printed = if json {
        crate::output::json(&serde_json::json!({ "hits": hits }))
    } else {
        for hit in hits {
            outln!("{}", line(hit));
        }
        ExitCode::SUCCESS
    };
    if hits.is_empty() {
        ExitCode::FAILURE
    } else {
        printed
    }
}

/// `@7  work  5012 up  the matched line`.
fn line(hit: &Hit) -> String {
    let session = hit.session.as_deref().unwrap_or("-");
    format!("{}  {session}  {} up  {}", hit.pane, hit.lines_up, hit.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_reads_pane_session_distance_and_line() {
        let hit = Hit {
            pane: "@7".to_owned(),
            session: Some("work".to_owned()),
            lines_up: 5012,
            nth: 0,
            text: "error: disk full".to_owned(),
        };
        assert_eq!(line(&hit), "@7  work  5012 up  error: disk full");
    }

    #[test]
    fn the_pattern_is_required_and_the_limit_parses() {
        let parsed = crate::parse_cli(["phux", "search", "--limit", "5", "--json", "boom"])
            .ok()
            .and_then(|cli| cli.command);
        let Some(crate::commands::Command::Search(args)) = parsed else {
            panic!("expected the search variant");
        };
        assert_eq!(
            (args.pattern.as_str(), args.limit, args.json.json),
            ("boom", 5, true)
        );
        assert!(crate::parse_cli(["phux", "search"]).is_err());
    }
}
