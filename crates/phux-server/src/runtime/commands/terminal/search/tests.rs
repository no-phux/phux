use super::*;
use crate::runtime::apps::terminal::test_support::{seeded_terminal, terminal_state};
use crate::runtime::test_support::local;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn query(panes: Vec<ResourceId>) -> SearchQuery {
    SearchQuery {
        panes,
        text: "secret".to_owned(),
        exact: true,
        each: 9,
        limit: 9,
        after: None,
    }
}

/// A grant on one pane finds nothing in another, and nothing says that the
/// other is there.
#[tokio::test(start_paused = true)]
async fn a_search_leaves_out_panes_the_grant_does_not_cover() -> Tested {
    local(async {
        let state = terminal_state();
        let panes: Vec<ResourceId> = state.with_mut(|s| -> Tested<_> {
            let session = s.seed_empty_session("work").ok_or("no session")?;
            (0..2)
                .map(|_| {
                    let pane = s.add_pane_to_session(session).ok_or("no pane")?;
                    let bundle = seeded_terminal(20, 5, b"a secret");
                    tokio::task::spawn_local(bundle.actor.run());
                    Ok(s.register_resource_handle(
                        pane,
                        bundle.handle,
                        bundle.token,
                    )?)
                })
                .collect()
        })?;
        let client = ClientId(7);
        let found = async |scope: &str| {
            let scopes = crate::policy::testing::parse_scopes(&[scope]);
            let grant = crate::policy::testing::scoped_grant(&scopes, None)?;
            state.with_mut(|s| s.set_connection_grant(client, grant));
            match handle_search(&state, client, query(panes.clone())).await {
                CommandResult::OkWith(CommandValue::Json(json)) => {
                    Tested::Ok(serde_json::from_str::<SearchPage>(&json)?)
                }
                other => panic!("{other:?}"),
            }
        };
        let id = panes[1].local_id().ok_or("not here")?;
        let one = found(&format!("observe@terminal:{id}")).await?;
        assert_eq!(one.hits.iter().map(|hit| hit.pane).collect::<Vec<_>>(), [1]);
        assert_eq!((one.rows, one.next), (5, None));
        assert_eq!(found("observe@global").await?.hits.len(), 2);
        Ok(())
    })
    .await
}

/// A satellite counts only the panes it was asked about, and its answer is
/// not trusted.
#[test]
fn places_are_translated_for_a_satellite_and_back() {
    let host = SatelliteHost::new("h");
    let mut asked = query(
        (1..=4)
            .map(|id| ResourceId::satellite(host.clone(), id))
            .collect(),
    );
    let at = |pane| SearchAt {
        pane,
        up: 5,
        rows: 50,
        hits: 1,
    };
    asked.after = Some(at(2));
    let kept = [0, 2, 3];
    let sent = |kept: &[usize]| narrowed(asked.clone(), kept).map(|sent| (sent.panes, sent.after));
    let panes = [1, 3, 4].map(ResourceId::local).to_vec();
    assert_eq!(sent(&kept), Some((panes, Some(at(1)))));
    // The pane it was in is out of reach now: from the next one's start.
    let start = SearchAt {
        pane: 1,
        ..SearchAt::default()
    };
    assert_eq!(sent(&[0, 3]).map(|sent| sent.1), Some(Some(start)));
    assert_eq!(sent(&[0]), None);

    let answered = |pane, at, text: &str| {
        let hit = phux_protocol::search::SearchHit {
            pane,
            up: 0,
            text: text.to_owned(),
            at,
            count: 1,
        };
        let page = SearchPage {
            hits: vec![hit],
            ..SearchPage::default()
        };
        widened(&serde_json::to_string(&page).ok()?, &kept, (1, 1)).map(|page| page.hits[0].pane)
    };
    assert_eq!(answered(1, 0, "\u{e9}"), Some(2));
    assert_eq!(answered(3, 0, "a"), None, "a pane nobody asked about");
    assert_eq!(answered(1, 1, "\u{e9}"), None, "inside a letter");
    assert_eq!(answered(1, 0, "a\nb"), None, "more than a line");
    let widened = |json: &str| widened(json, &kept, (1, 1));
    assert_eq!(widened("[]"), None);
    let next = |pane| {
        format!(
            r#"{{"hits":[],"rows":0,"next":{{"pane":{pane},"up":1,"rows":1,"hits":0}},"skipped":[{{"pane":{pane},"why":"no_text"}}]}}"#
        )
    };
    let places = widened(&next(1)).map(|page| (page.next.map(|at| at.pane), page.skipped[0].pane));
    assert_eq!(places, Some((Some(2), 2)));
    assert_eq!(widened(&next(0)), None, "back to a pane before");
}
