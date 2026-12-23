//! What a screen reader is told unasked, through a real window: attention
//! from another pane, and the focused terminal's new output.

use rune::Runtime;
use rune::rune_json::Value;

use crate::desk::Desk;
use crate::test_support::drive::{TICK, run_frames, settle_frames};
use crate::test_support::scene::Scene;
use crate::test_support::terminal::Replica;
use crate::test_support::{SCALE, SIZE};

/// The window's announcer: Rune's one live region, and what it says.
fn announced(rt: &Runtime<Desk>) -> Option<(String, String)> {
    fn find(node: &Value) -> Option<&Value> {
        let live = node["states"].as_array().is_some_and(|s| {
            s.iter()
                .any(|s| s.as_str().is_some_and(|s| s.starts_with("live-")))
        });
        if node["role"] == "status" && live {
            return Some(node);
        }
        node["children"].as_array()?.iter().find_map(find)
    }
    let tree = rt.accessibility_json();
    let node = find(&tree)?;
    let words = node["name"]
        .as_str()?
        .trim_end_matches('\u{200B}')
        .to_owned();
    let how = node["states"].to_string();
    Some((words, how))
}

/// The poll's reader steps: Rune's word, the alerts, then what is said.
fn hear(d: &mut Desk, clock: f64, tx: &mut rune::Tx) -> bool {
    d.clock = clock;
    d.follow_reader(tx);
    d.sync_alerts();
    d.speak(tx);
    true
}

/// The gallery's populated window: the first terminal has the keyboard;
/// codex in another pane needs you.
fn scene() -> Runtime<Desk> {
    let scene = Scene::new(str::to_owned, true);
    let mut rt = crate::test_support::app(scene.desk, SIZE, SCALE);
    rt.poll = Some(hear);
    rt.frame(0.0);
    rt.update(Scene::arrive(scene.topology, scene.agents));
    rt
}

#[test]
fn an_agent_needing_you_in_another_pane_is_said_at_once() {
    let mut rt = scene();
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    settle_frames(&mut rt, 3, TICK);
    let (words, how) = announced(&rt).expect("something said");
    assert!(words.contains("codex needs you"), "{words}");
    assert!(how.contains("live-assertive"), "{how}");
}

#[test]
fn without_a_reader_attention_is_dropped_each_poll() {
    let mut rt = scene();
    settle_frames(&mut rt, 3, TICK);
    assert!(rt.state.inbox.alerts.take_fresh().is_empty(), "drained");
    assert!(announced(&rt).is_none_or(|(words, _)| words.is_empty()));
}

/// One terminal at a prompt, its keyboard's, read aloud.
fn prompt() -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    replica.feed("\x1b[2J\x1b[H$ ");
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    desk.set_assistive_reader(true);
    let mut rt = crate::test_support::app(desk, SIZE, SCALE);
    rt.poll = Some(hear);
    run_frames(&mut rt, 2);
    (replica, rt)
}

#[test]
fn a_finished_line_is_read_aloud_and_its_command_is_not() {
    let (mut replica, mut rt) = prompt();
    replica.feed("printf 'done\\n'\r\ndone\r\n$ ");
    // Two polls: one sees the line, the next says it once it settled.
    settle_frames(&mut rt, 2, 0.35);
    let (words, how) = announced(&rt).expect("said");
    assert_eq!(words, "done");
    assert!(how.contains("live-polite"), "{how}");
}

#[test]
fn typing_and_a_switched_off_setting_say_nothing() {
    let (mut replica, mut rt) = prompt();
    replica.feed("ls -la");
    settle_frames(&mut rt, 3, 0.2);
    assert!(
        announced(&rt).is_none_or(|(words, _)| words.is_empty()),
        "echo"
    );
    rt.update(|d, _| d.toggle_read_output());
    replica.feed("\r\ntotal 0\r\n$ ");
    settle_frames(&mut rt, 3, 0.2);
    assert!(
        announced(&rt).is_none_or(|(words, _)| words.is_empty()),
        "off"
    );
    assert!(!rt.state.read_output());
}
