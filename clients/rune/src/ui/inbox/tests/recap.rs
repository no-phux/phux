//! A finished agent's row says what its turn did: its last message and the
//! working directory's changes (`phux.recap/v1`), with no row outside a repo.

use phux_client_core::recap::{DiffStat, Recap};
use rune::Runtime;

use super::{Desk, fixture};
use crate::test_support::drive::settle_layout;
use crate::test_support::server::{agent, pane, session};

/// Pane 2 off screen, its claude done, with `recap` on the pane.
fn finished(phone: bool, recap: Option<Recap>) -> Runtime<Desk> {
    let (_, mut rt) = fixture((1100, 720), phone, 1.0);
    rt.update(move |d, tx| {
        let phux = session(1, "phux", 1);
        let mut done = pane(2, &phux, "money", None);
        done.recap = recap;
        let panes = vec![pane(1, &phux, "shell", None), done];
        d.connection.topology = Some(crate::desk::topology(vec![phux], panes));
        d.activities.apply(&agent(2, "claude", "done"), &[]);
        d.toggle_inbox();
        tx.instant();
    });
    settle_layout(&mut rt);
    rt
}

fn texts(rt: &Runtime<Desk>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter_map(|e| e.text.clone())
        .collect()
}

#[test]
fn a_finished_agent_shows_its_last_message_and_files_changed() {
    let message = "Fixed the rounding in the money helper.";
    for phone in [false, true] {
        let recap = Recap {
            message: message.into(),
            diff: Some(DiffStat {
                files: 1,
                added: 1,
                deleted: 1,
            }),
        };
        let rt = finished(phone, Some(recap));
        let shown = texts(&rt);
        assert!(shown.iter().any(|t| t == message), "{shown:?}");
        assert!(
            shown.iter().any(|t| t == "1 file changed +1 \u{2212}1"),
            "{shown:?}"
        );
        // Outside a repository: the message, no files row.
        let rt = finished(
            phone,
            Some(Recap {
                message: message.into(),
                diff: None,
            }),
        );
        let shown = texts(&rt);
        assert!(shown.iter().any(|t| t == message));
        assert!(!shown.iter().any(|t| t.contains("changed")), "{shown:?}");
        // Before any turn stopped: nothing extra.
        let rt = finished(phone, None);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| { e.key.as_deref().is_some_and(|k| k.starts_with("recap-")) })
        );
    }
}
