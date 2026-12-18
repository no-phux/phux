//! Sessions tells a session's same-named panes apart, and a shell's bell is
//! not something that needs you.
use super::*;
use phux_client_runtime::control::Event;

type Checked = Result<(), String>;

/// `w8` holding three shells named `bash`, all in the same folder.
fn three_shells(rt: &mut Runtime<Desk>) {
    let (session, window) = (SessionId::new(1), WindowId::new(1));
    let bash = |n| {
        ResourceInfo::new(ResourceId::local(n), window, 80, 24)
            .with_session(Some(session))
            .with_title(Some("bash".into()))
            .with_cwd(Some("/home/field/w8".into()))
    };
    let snapshot = SessionSnapshot::new(session, window, ResourceId::local(1))
        .with_sessions(vec![SessionInfo::new(session, "w8")])
        .with_resources(vec![bash(1), bash(2), bash(3)]);
    set_inventory(rt, &snapshot);
}

fn open_sessions(rt: &mut Runtime<Desk>) {
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.open_phone_sessions();
        tx.instant();
    });
    settle_ticks(rt);
}

fn titles(rt: &Runtime<Desk>) -> Vec<String> {
    let mut titles: Vec<_> = (rt.elements().into_iter())
        .filter(|e| {
            (e.key.as_deref()).is_some_and(|k| k.starts_with("phone-session-pane-title-"))
        })
        .filter_map(|e| e.text)
        .collect();
    titles.sort();
    titles
}

#[test]
fn sessions_tells_same_named_panes_apart() -> Checked {
    let (_client, mut rt) = fixture();
    three_shells(&mut rt);
    open_sessions(&mut rt);
    let titles = titles(&rt);
    if titles != ["bash", "bash 2", "bash 3"] {
        return Err(format!("three rows told apart: {titles:?}"));
    }
    Ok(())
}

#[test]
fn a_shell_bell_is_not_needs_you() -> Checked {
    let (_client, mut rt) = fixture();
    three_shells(&mut rt);
    rt.update(|d, _| {
        let bell = Event::Bell {
            terminal_id: ResourceId::local(2),
        };
        d.activities.apply(&bell, &[]);
    });
    open_sessions(&mut rt);
    if rt.find("phone-needs-you").is_some() {
        return Err("a bell in a shell asks nobody anything".to_owned());
    }
    Ok(())
}
