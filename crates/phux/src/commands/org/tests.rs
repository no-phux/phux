use phux_protocol::ids::KEY_MIN_PREFIX;

use super::restore_report::restore_lines;
use super::*;

#[test]
fn keys_print_as_their_shortest_unique_prefix() {
    let mut near = [7; 16];
    near[15] = 8;
    let (a, b) = (
        ResourceKey::new([7; 16]).expect("non-zero"),
        ResourceKey::new(near).expect("non-zero"),
    );
    let alone = KeyNames::new([*a.as_bytes()]).display(*a.as_bytes());
    assert_eq!(alone.len(), 1 + KEY_MIN_PREFIX);
    assert!(a.to_string().starts_with(&alone[1..]), "{alone} vs {a}");
    let crowded = KeyNames::new([*a.as_bytes(), *b.as_bytes()]);
    let (da, db) = (
        crowded.display(*a.as_bytes()),
        crowded.display(*b.as_bytes()),
    );
    assert!(da.len() > 1 + KEY_MIN_PREFIX, "{da}");
    assert_ne!(da, db);
    assert!(!b.to_string().starts_with(&da[1..]), "{da} also names {b}");
}

#[test]
fn rename_tells_a_pane_from_a_session() {
    assert!(!names_resource("work"));
    assert!(names_resource("@3"));
    assert!(names_resource("work:0.1"));
    assert!(names_resource("^ab23cd"));
    assert!(!names_resource(""));
}

#[test]
fn restore_summarizes_and_names_each_refusal() {
    use phux_protocol::ids::OperationId;
    use phux_protocol::wire::frame::Refusal;
    let ok = ResourceKey::new([1; 16]).expect("non-zero");
    let refused = ResourceKey::new([2; 16]).expect("non-zero");
    let operation = OperationId::new([3; 16]).expect("non-zero");
    let results = vec![
        (
            ok,
            Ok(Committed::new(
                operation,
                phux_protocol::ids::Revision::new(2),
            )),
        ),
        (refused, Err(OrgError::Refused(Refusal::ExecutionUncertain))),
    ];
    let lines = restore_lines(&KeyNames::default(), &results, Some("work"), false);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], "relaunched 1 of 2 panes in work");
    assert!(lines[1].contains("refused"), "{lines:?}");
    let lines = restore_lines(&KeyNames::default(), &results, None, true);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[1].ends_with("relaunched"), "{lines:?}");
}

#[test]
fn restore_names_the_review_for_an_untrusted_recipe() {
    use phux_protocol::wire::frame::Refusal;
    let key = ResourceKey::new([4; 16]).expect("non-zero");
    let untrusted = OrgError::Refused(Refusal::InvalidArgument {
        field: "archived_recipe".into(),
        reason: "phux won't run this saved command again until you approve it".into(),
    });
    let names = KeyNames::new([*key.as_bytes()]);
    let shown = names.display(*key.as_bytes());
    let lines = restore_lines(&names, &[(key, Err(untrusted))], None, false);
    assert_eq!(lines[0], "relaunched 0 of 1 pane");
    assert_eq!(
        lines[1],
        format!("  {shown}  refused: phux won't run this saved command again until you approve it")
    );
    assert_eq!(
        lines[2],
        format!("  {shown}  review and approve it: phux relaunch {shown} --approve-raw")
    );
    let other = OrgError::Refused(Refusal::ExecutionUncertain);
    assert_eq!(
        restore_lines(&names, &[(key, Err(other))], None, false).len(),
        2
    );
}

#[test]
fn the_dry_run_reads_the_servers_plan_and_names_a_refusal() {
    let plan = super::restore_report::parse_plan(
        br#"{"a":{"action":"resume opencode session ses_1"},"b":{"refused":"invalid archived_recipe: no"},"c":{}}"#,
    );
    assert_eq!(plan["a"], "resume opencode session ses_1");
    assert_eq!(plan["b"], "refused: invalid archived_recipe: no");
    assert!(!plan.contains_key("c"));
    assert!(super::restore_report::parse_plan(b"not json").is_empty());
}

#[test]
fn rm_refusals_point_at_phux_kill() {
    use phux_protocol::wire::frame::Refusal as WireRefusal;
    let running = OrgError::Refused(WireRefusal::InvalidArgument {
        field: "resource".into(),
        reason: "execution is current; terminate it first".into(),
    });
    let pane_refusal = raw_relaunch::refusal("rm", "@2", &running);
    assert_eq!(pane_refusal.exit, 2);
    assert_eq!(
        pane_refusal.err.remedy,
        "stop it first with `phux kill -- '@2'`"
    );

    let non_empty = OrgError::Refused(WireRefusal::NotEmpty { members: 2 });
    let session_refusal = raw_relaunch::refusal("rm", "work; echo hi", &non_empty);
    assert_eq!(session_refusal.exit, 2);
    assert!(
        session_refusal
            .err
            .remedy
            .contains("`phux kill -- 'work; echo hi'`"),
        "{}",
        session_refusal.err.remedy
    );
}

/// A layout the server would not hand over says nothing about the tab: the
/// verb reports the read, not a missing target.
#[tokio::test]
async fn an_unread_layout_is_not_a_missing_target() -> Result<(), Box<dyn std::error::Error>> {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{ArrangementDoc, Refusal as Refused, SessionLifetime};

    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    fixture.shell(work);
    fixture.arrangement(work, ArrangementDoc::default());
    let fixture = fixture.refuse_next("arrangement_get", Refused::ExecutionUncertain);
    let inventory = fixture.inventory();
    let dir = tempfile::tempdir()?;
    let (socket, _server) = serve_one(dir.path(), ScriptSpec::new().organization(fixture));
    let mut conn = Connection::connect(&socket).await?;
    let refusal = resolve(&mut conn, &inventory, "work:0", "relaunch").await;
    let refusal = refusal.err().ok_or("resolved without a layout")?;
    assert_eq!((refusal.err.code, refusal.exit), (codes::PARTIAL_VIEW, 3));
    assert!(refusal.err.message.contains("could not read the layout"));
    Ok(())
}
