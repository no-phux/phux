//! `SEARCH` on a satellite's Terminals: the satellite looks, and the hub
//! names the Terminals by their places in the client's own query.

use super::*;
use phux_protocol::search::{SearchPage, SearchQuery};

async fn search_via_hub(hub: &mut UnixStream, request_id: u32, query: SearchQuery) -> SearchPage {
    let (result, _) = command_via_hub(hub, request_id, Command::Search { query }).await;
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        panic!("SEARCH via the hub: {result:?}");
    };
    serde_json::from_str(&json).unwrap()
}

#[test]
fn a_satellite_terminal_is_searched_by_the_satellite() {
    phux_server_testkit::run_local(async {
        let seed = phux_server_testkit::sh("echo far-away; sleep 60");
        let fed = Fed::boot_with(Some(seed), None).await;
        let mut hub = fed.linked_hub().await;
        let query = SearchQuery {
            // The satellite has no such Terminal, so its answer is for the second.
            panes: vec![ResourceId::satellite("sat", 9_999), fed.sat_id()],
            text: "FAR-away".to_owned(),
            exact: false,
            each: 5,
            limit: 5,
            after: None,
        };

        let deadline = Instant::now() + STEP_DEADLINE;
        let mut asked = 0;
        // The seeded program may not have printed yet.
        let page = loop {
            asked += 1;
            let page = search_via_hub(&mut hub, asked, query.clone()).await;
            if !page.hits.is_empty() {
                break page;
            }
            assert!(Instant::now() < deadline, "{page:?}");
        };
        let hit = &page.hits[0];
        assert_eq!((hit.pane, hit.text.as_str()), (1, "far-away"), "{page:?}");
        assert_eq!(page.next, None);

        fed.shutdown().await;
    });
}
