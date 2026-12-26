use super::*;

fn terminal(n: u32) -> Target {
    Target::Terminal {
        id: ResourceId::local(n),
        session: "s".to_owned(),
    }
}

fn raised(id: &str, target: Target) -> Alert {
    Alert {
        id: id.to_owned(),
        title: String::new(),
        body: String::new(),
        target,
        status: Some(Status::Blocked),
        actions: Actions::None,
        urgent: true,
    }
}

#[test]
fn posts_once_and_takes_it_back_when_gone() {
    let mut t = Tracker::default();
    let a = raised("a", terminal(1));
    let first = t.sync(vec![a.clone()], |_| false, false);
    assert_eq!(first.post, vec![a.clone()]);
    assert!(t.sync(vec![a], |_| false, false).post.is_empty());
    assert_eq!(t.target("a"), Some(terminal(1)));
    let gone = t.sync(Vec::new(), |_| false, false);
    assert_eq!(gone.remove, vec!["a".to_owned()]);
    assert!(t.target("a").is_none());
}

#[test]
fn nothing_posts_for_what_you_can_see() {
    let mut t = Tracker::default();
    let a = raised("a", terminal(1));
    assert!(t.sync(vec![a.clone()], |_| true, false).post.is_empty());
    // Looking away from something already known does not raise it.
    assert!(t.sync(vec![a], |_| false, false).post.is_empty());
}

#[test]
fn looking_at_a_delivered_alert_takes_it_back() {
    let mut t = Tracker::default();
    let a = raised("a", terminal(1));
    t.sync(vec![a.clone()], |_| false, false);
    let seen = t.sync(vec![a], |_| true, false);
    assert_eq!(seen.remove, vec!["a".to_owned()]);
}

#[test]
fn a_replay_while_quiet_stays_quiet_afterwards() {
    let mut t = Tracker::default();
    let a = raised("a", terminal(1));
    assert!(t.sync(vec![a.clone()], |_| false, true).post.is_empty());
    assert!(t.sync(vec![a], |_| false, false).post.is_empty());
}

#[test]
fn a_new_question_is_a_new_alert() {
    let mut t = Tracker::default();
    t.sync(vec![raised("a", terminal(1))], |_| false, false);
    let next = t.sync(vec![raised("b", terminal(1))], |_| false, false);
    assert_eq!(next.post.len(), 1);
    assert_eq!(next.remove, vec!["a".to_owned()]);
}

#[test]
fn a_reader_hears_each_new_alert_once_wherever_it_is() {
    let mut alerts = Alerts::default();
    let item = |n: u32| {
        Item::Terminal(inbox::Waiting {
            terminal: ResourceId::local(n),
            session: "s".to_owned(),
            label: format!("agent {n}"),
            agent: None,
            kind: None,
            mark: Mark::Blocked,
            ask: None,
            host: None,
            background: false,
            recap: None,
        })
    };
    let on = |_: &ResourceId| PaneNotify::On;
    alerts.connected();
    alerts.sync(&[item(1)], |_| false, on, true);
    assert!(alerts.take_fresh().is_empty(), "a replay is old news");
    alerts.quiet_until = None;
    // On screen and with notifications off, the reader still hears it.
    alerts.sync(&[item(1), item(2)], |_| true, on, false);
    let fresh = alerts.take_fresh();
    assert_eq!(fresh.len(), 1, "{fresh:?}");
    assert_eq!(fresh[0].id, format!("{}:blocked", ResourceId::local(2)));
    assert!(fresh[0].urgent);
    alerts.sync(&[item(1), item(2)], |_| true, on, false);
    assert!(
        alerts.take_fresh().is_empty(),
        "the same item twice is said once"
    );
}

fn waiting(mark: Mark, ask: Option<&str>) -> Item {
    Item::Terminal(inbox::Waiting {
        terminal: ResourceId::local(1),
        session: "s".to_owned(),
        label: "build".to_owned(),
        agent: Some("claude".to_owned()),
        kind: None,
        mark,
        ask: ask.map(|id| crate::activity::Ask {
            id: id.to_owned(),
            text: "Proceed?".to_owned(),
            suggestions: Vec::new(),
            since: None,
            surface: None,
        }),
        host: None,
        background: false,
        recap: None,
    })
}

fn held() -> Item {
    use phux_client_runtime::approvals::{Approval, Requester};
    Item::Approval(Approval {
        id: "a".repeat(32),
        requester: Requester {
            client: 7,
            credential_id: None,
            client_name: Some("claude".to_owned()),
        },
        method: "KILL_RESOURCE".to_owned(),
        signal: None,
        subjects: Vec::new(),
        says: None,
        sent: None,
        credential: None,
        requested_at_ms: 0,
        expires_at_ms: 0,
    })
}

fn click(id: &str, info: &[(&str, &str)]) -> Click {
    Click {
        id: id.to_owned(),
        info: info
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

#[test]
#[cfg(not(target_os = "linux"))]
fn a_held_action_offers_approve_and_deny_and_a_question_a_reply() {
    let approval = alert(&held()).expect("an alert");
    let expected = rune_notify::Notification::new(&approval.id, &approval.title)
        .body(&approval.body)
        .action("approve", "Approve")
        .action("deny", "Deny");
    assert_eq!(actions::notification(&approval), expected);
    let asked = alert(&waiting(Mark::Blocked, Some("q1"))).expect("an alert");
    let expected = rune_notify::Notification::new(&asked.id, &asked.title)
        .body(&asked.body)
        .reply("reply", "Answer…", "Send");
    assert_eq!(actions::notification(&asked), expected);
    // An agent protocol's question is answered where it's asked.
    let acp = alert(&waiting(Mark::Blocked, Some("acp-question:1"))).expect("an alert");
    assert_eq!(acp.actions, Actions::None);
    let done = alert(&waiting(Mark::Done, None)).expect("an alert");
    assert_eq!(done.actions, Actions::None);
}

#[test]
fn clicks_answer_decide_or_open() {
    let approval = alert(&held()).expect("an alert");
    let approve = click(&approval.id, &[("rune.action", "approve")]);
    assert_eq!(
        actions::picked(&approve, &approval.target, &approval.actions),
        Picked::Decide {
            id: "a".repeat(32),
            decision: phux_client_runtime::approvals::Decision::Approve
        }
    );
    let asked = alert(&waiting(Mark::Blocked, Some("q1"))).expect("an alert");
    let reply = click(
        &asked.id,
        &[("rune.action", "reply"), ("rune.input.reply", " yes ")],
    );
    assert_eq!(
        actions::picked(&reply, &asked.target, &asked.actions),
        Picked::Answer {
            terminal: ResourceId::local(1),
            question: "q1".to_owned(),
            text: "yes".to_owned()
        }
    );
    // A plain click, an empty answer, or a button never offered opens it.
    let open = Picked::Open(asked.target.clone());
    let plain = click(&asked.id, &[]);
    assert_eq!(actions::picked(&plain, &asked.target, &asked.actions), open);
    let empty = click(
        &asked.id,
        &[("rune.action", "reply"), ("rune.input.reply", " ")],
    );
    assert_eq!(actions::picked(&empty, &asked.target, &asked.actions), open);
    let stray = click(&asked.id, &[("rune.action", "approve")]);
    assert_eq!(actions::picked(&stray, &asked.target, &asked.actions), open);
}

#[test]
fn a_queued_click_is_read_through_what_its_alert_offered() {
    let mut alerts = Alerts::default();
    let items = [held()];
    alerts.sync(&items, |_| false, |_| PaneNotify::On, true);
    let id = alert(&items[0]).expect("an alert").id;
    alerts
        .clicks
        .lock()
        .expect("clicks")
        .push(click(&id, &[("rune.action", "deny")]));
    assert!(alerts.clicked());
    let picked = alerts.take_clicks();
    assert!(matches!(
        picked.as_slice(),
        [Picked::Decide {
            decision: phux_client_runtime::approvals::Decision::Deny,
            ..
        }]
    ));
    let _ = crate::dock::record::take();
}

#[test]
fn each_status_raises_what_its_channels_say() {
    let _ = crate::dock::record::take();
    let config = phux_config_core::loader::parse_client(
        "[rune.activity.done]\nnotify = false\nbadge = false\nsound = \"Glass\"\n",
        std::path::Path::new("c.toml"),
    )
    .expect("parses");
    let mut alerts = Alerts {
        policy: Policy::new(&config.rune.activity, config.notifications),
        ..Alerts::default()
    };
    let blocked = waiting(Mark::Blocked, None);
    let on = |_: &ResourceId| PaneNotify::On;
    alerts.sync(&[blocked.clone(), held()], |_| false, on, true);
    let asked = crate::dock::record::take();
    assert_eq!(
        asked.bounced,
        vec![true, true],
        "blocked bounces until seen"
    );
    assert_eq!(alerts.badge, 2);
    // Seeing it stops its bounce.
    alerts.sync(&[blocked, held()], |_| true, on, true);
    let mut stopped = crate::dock::record::take().stopped;
    stopped.sort_unstable();
    assert_eq!(stopped, vec![1, 2]);
    // Done: no notification, no count, but its own sound.
    let mut done = waiting(Mark::Done, None);
    if let Item::Terminal(w) = &mut done {
        w.terminal = ResourceId::local(2);
    }
    alerts.sync(&[done], |_| false, on, true);
    let asked = crate::dock::record::take();
    assert!(asked.bounced.is_empty());
    assert_eq!(asked.played, vec![Sound::Named("Glass".into())]);
    assert_eq!(alerts.badge, 0);
    // Notifications off: nothing raised at all.
    let mut quiet = Alerts::default();
    quiet.sync(&[waiting(Mark::Failed, None)], |_| false, on, false);
    assert_eq!(
        crate::dock::record::take(),
        crate::dock::record::Asked::default()
    );
}

/// An agent is named as the one asking; a plain shell's tab name is where
/// the question is, so it leads the body, never the title.
#[test]
fn a_banner_names_the_agent_or_a_terminal() {
    let Some(agent) = alert(&waiting(Mark::Blocked, Some("q1"))) else {
        panic!("an ask alerts")
    };
    assert!(agent.title.starts_with("claude "), "{}", agent.title);
    assert_eq!(agent.body, "Proceed?");
    let Item::Terminal(mut plain) = waiting(Mark::Blocked, Some("q1")) else {
        unreachable!()
    };
    plain.agent = None;
    plain.label = "zsh · ~".to_owned();
    let Some(shell) = alert(&Item::Terminal(plain)) else {
        panic!("an ask alerts")
    };
    assert!(shell.title.starts_with("A terminal "), "{}", shell.title);
    assert_eq!(shell.body, "zsh · ~: Proceed?");
}
