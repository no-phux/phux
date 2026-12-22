//! One block, or a list.

use phux_client::blocks::only_one;
use phux_protocol::v2::words::Phrase;
use phux_protocol::v2::{Kept, Match};
use serde_json::json;

fn found(n: u32, name: Option<&str>) -> Kept<Match> {
    let key = "a".repeat(26);
    let made_by = json!({"creator": "acme.board", "flavor": "wide", "from": null});
    let found = json!({"block": {"host": key, "block": key}, "alias": n, "name": name,
        "session": key, "made_by": made_by});
    serde_json::from_value(found).unwrap()
}

#[test]
fn two_blocks_on_one_edge_are_listed_and_none_is_picked() {
    let right = Phrase::read("right", None).unwrap();
    let one = [found(7, None)];
    assert_eq!(only_one(&right, &one).unwrap().alias.0, 7);
    let two = [found(7, Some("te\nsts")), found(9, None)];
    let refused = only_one(&right, &two).unwrap_err();
    assert_eq!(refused.reason(), "ambiguous_target");
    assert_eq!(
        refused.to_string(),
        "`right` could mean 2 blocks: @7 te sts, @9 wide; name one of them"
    );
    let listed = serde_json::to_value(&refused.candidates).unwrap();
    assert_eq!(
        (&listed[0]["at"], &listed[0]["name"]),
        (&json!("@7"), &json!("te\nsts"))
    );
    assert_eq!(
        (&listed[1]["creator"], &listed[1]["name"]),
        (&json!("acme.board"), &json!(null))
    );
    let none = only_one(&right, &[]).unwrap_err();
    assert_eq!(none.reason(), "target_not_found");
    assert_eq!(none.to_string(), "`right` names no block");
    let parent = Phrase::read("parent", None).unwrap();
    let none = only_one(&parent, &[]).unwrap_err();
    assert_eq!(
        none.to_string(),
        "`parent` names no block; the block that opened you is `starter`"
    );
}
