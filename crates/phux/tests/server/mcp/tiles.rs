use serde_json::json;

use super::{Mcp, shell};
use crate::page::{set_chrome, site};
use crate::server::Server;

/// An agent shows a person what it made, and then what became of it.
#[test]
fn an_agent_shows_a_file() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let plan = server.home.path().join("plan.md");
    let show = json!({ "what": plan, "target": at });
    std::fs::write(&plan, "# One").unwrap();
    let first = mcp.does("phux_show", &show);
    std::fs::write(&plan, "# Two").unwrap();
    let again = mcp.does("phux_show", &show);
    assert_eq!(first["resource_id"], again["resource_id"]);
    assert_eq!(
        (&first["new"], &again["new"]),
        (&json!(true), &json!(false))
    );
}

/// An agent opens a page, fills in what is there, and looks at it.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_used_by_its_tools() {
    let server = Server::new();
    set_chrome(server.home.path());
    let mut mcp = Mcp::on(&server);
    shell(&mut mcp);
    let open = json!({ "name": "chrome", "url": format!("{}one", site()) });
    let opened = mcp.does("phux_app_open", &open);
    let page = format!("@{}", opened["terminal_id"]);
    let shows = |mcp: &mut Mcp, what: &str| {
        let until = json!({ "target": page, "until": what, "timeout_secs": 20 });
        let tree = mcp.does("phux_tree_wait", &until);
        assert_eq!(tree["outcome"], "matched", "{tree}");
    };
    shows(&mut mcp, "textbox");
    mcp.does(
        "phux_document_click",
        &json!({ "target": page, "x": 20, "y": 20 }),
    );
    mcp.does(
        "phux_document_type",
        &json!({ "target": page, "text": "by an agent" }),
    );
    shows(&mut mcp, "by an agent at 0");
    mcp.does(
        "phux_document_scroll",
        &json!({ "target": page, "dx": 0, "dy": 70 }),
    );
    shows(&mut mcp, "by an agent at 70");
    let picture = mcp.does("phux_surface_snapshot", &json!({ "target": page }));
    assert_eq!(picture["format"], "png", "{picture}");
    let never = json!({ "target": page, "until": "no such words", "timeout_secs": 1 });
    assert_eq!(mcp.does("phux_tree_wait", &never)["outcome"], "timed_out");
}
