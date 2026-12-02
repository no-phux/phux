use super::*;

fn planet(name: &str) -> Machine {
    Machine {
        name: name.to_owned(),
        online: true,
        agents: Vec::new(),
        known: true,
        note: None,
    }
}

fn names(planets: &[Machine]) -> Vec<&str> {
    planets.iter().map(|p| p.name.as_str()).collect()
}

/// The pitch's squads keep their third when a machine needs you.
#[test]
fn squads_keep_their_third_when_a_machine_needs_you() {
    let hosts = ["macbook".to_owned(), "powerhouse-1".to_owned()];
    // Needs-you-first, as the galaxy hands them over.
    let mut planets = vec![planet("powerhouse-1"), planet(LOCAL), planet("macbook")];
    fleet_in_machine_order(&mut planets, None, &hosts);
    assert_eq!(names(&planets), [LOCAL, "macbook", "powerhouse-1"]);
    let mut planets = vec![planet(LOCAL), planet("powerhouse-1"), planet("macbook")];
    fleet_in_machine_order(&mut planets, Some("powerhouse-1"), &hosts);
    assert_eq!(names(&planets), ["powerhouse-1", LOCAL, "macbook"]);
}

/// The kitchen's lines: this one, this computer, the registry's, then
/// machines the registry doesn't list, in the order they came.
#[test]
fn kitchen_lines_keep_connected_local_registry_order() {
    let hosts = ["macbook".to_owned(), "powerhouse-1".to_owned()];
    let mut planets = vec![
        planet("stray"),
        planet("powerhouse-1"),
        planet(LOCAL),
        planet("other"),
        planet("macbook"),
        planet("mini"),
    ];
    fleet_in_machine_order(&mut planets, Some("mini"), &hosts);
    assert_eq!(
        names(&planets),
        ["mini", LOCAL, "macbook", "powerhouse-1", "stray", "other"]
    );
}

/// A window on a server with five agents: one working, two that need you,
/// one done and one idle. The replica keeps the terminals' client alive.
fn fleet() -> (Desk, crate::test_support::terminal::Replica) {
    use crate::test_support::server::{agent, pane, session, terminal_resources};
    let replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(std::sync::Arc::clone(&replica.client));
    desk.connection
        .seed_view_sources(vec![1; 16], &replica.sources);
    let phux = session(1, "phux", 1);
    let panes = (1..=5)
        .map(|n| pane(n, &phux, format!("pane {n}"), None))
        .collect();
    let mut topology = crate::desk::topology(vec![phux], panes);
    terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    for event in [
        agent(1, "claude", "working"),
        agent(2, "codex", "blocked"),
        agent(3, "claude", "done"),
        agent(4, "opencode", "blocked"),
        agent(5, "gemini", "idle"),
    ] {
        desk.activities.apply(&event, &[]);
    }
    (desk, replica)
}

/// `S` open over the fleet and laid out at a window's size.
fn opened<S: FleetScene>() -> (Desk, crate::test_support::terminal::Replica) {
    let (mut desk, replica) = fleet();
    desk.toggle_scene::<S>();
    desk.scene_laid_out::<S>(1280.0, 800.0);
    (desk, replica)
}

fn selected<S: FleetScene>(desk: &mut Desk) -> Option<ResourceId> {
    S::host(desk).scene.stage().selected.clone()
}

fn waiting<S: FleetScene>(desk: &mut Desk) -> Vec<ResourceId> {
    S::host(desk).scene.waiting_ids()
}

/// Run `check` for every fleet scene.
macro_rules! every_scene {
    ($check:ident) => {
        $check::<crate::hive::Hive>();
        $check::<crate::reef::Reef>();
        $check::<crate::kitchen::Kitchen>();
        $check::<crate::pitch::Pitch>();
        $check::<crate::pitlane::PitLane>();
    };
}

fn press_selects_then_opens<S: FleetScene>() {
    let (mut desk, _replica) = opened::<S>();
    let id = waiting::<S>(&mut desk)[0].clone();
    desk.scene_press::<S>(id.clone());
    assert_eq!(
        selected::<S>(&mut desk),
        Some(id.clone()),
        "{:?}",
        S::PLAYGROUND
    );
    assert_eq!(
        desk.playground,
        Some(S::PLAYGROUND),
        "one press only selects"
    );
    desk.scene_press::<S>(id);
    assert_eq!(
        desk.playground,
        None,
        "{:?}: a second press opens",
        S::PLAYGROUND
    );
}

#[test]
fn a_press_selects_and_a_second_opens_the_terminal() {
    every_scene!(press_selects_then_opens);
}

fn escape_lets_go_then_closes<S: FleetScene>() {
    let (mut desk, _replica) = opened::<S>();
    let id = waiting::<S>(&mut desk)[0].clone();
    desk.scene_press::<S>(id);
    desk.scene_escape::<S>();
    assert_eq!(selected::<S>(&mut desk), None, "{:?}", S::PLAYGROUND);
    assert_eq!(
        desk.playground,
        Some(S::PLAYGROUND),
        "the first Escape lets go"
    );
    desk.scene_escape::<S>();
    assert_eq!(
        desk.playground,
        None,
        "{:?}: the second closes",
        S::PLAYGROUND
    );
}

#[test]
fn escape_lets_go_then_closes_every_scene() {
    every_scene!(escape_lets_go_then_closes);
}

fn next_waiting_goes_round<S: FleetScene>() {
    let (mut desk, _replica) = opened::<S>();
    let waiting = waiting::<S>(&mut desk);
    assert_eq!(waiting.len(), 2, "{:?}", S::PLAYGROUND);
    let mut seen = Vec::new();
    for _ in 0..3 {
        desk.scene_next_waiting::<S>();
        seen.extend(selected::<S>(&mut desk));
    }
    assert_eq!(
        seen,
        [waiting[0].clone(), waiting[1].clone(), waiting[0].clone()],
        "{:?}",
        S::PLAYGROUND
    );
}

#[test]
fn next_waiting_goes_round_every_scene() {
    every_scene!(next_waiting_goes_round);
}

fn opens_at_the_themes_time_of_day<S: FleetScene>() {
    let (mut desk, _replica) = fleet();
    desk.toggle_scene::<S>();
    S::host(&mut desk).night.set(true);
    desk.scene_laid_out::<S>(1280.0, 800.0);
    let nt = night::<S>(&mut desk);
    assert_eq!(nt, 1.0, "{:?} opens at night, not fading in", S::PLAYGROUND);
}

#[test]
fn every_scene_opens_at_the_themes_time_of_day() {
    every_scene!(opens_at_the_themes_time_of_day);
}

fn lets_go_of_an_agent_that_leaves<S: FleetScene>(size: [f32; 2]) {
    let (mut desk, _replica) = fleet();
    desk.toggle_scene::<S>();
    desk.scene_laid_out::<S>(size[0], size[1]);
    let id = waiting::<S>(&mut desk)[0].clone();
    S::host(&mut desk).scene.stage_mut().selected = Some(id.clone());
    let topology = desk.connection.topology.as_mut().expect("a topology");
    topology.panes.retain(|p| p.terminal_id != id);
    topology.resources.retain(|r| r.id != id);
    desk.scene_laid_out::<S>(size[0], size[1]);
    assert_eq!(
        selected::<S>(&mut desk),
        None,
        "{:?} at {size:?}",
        S::PLAYGROUND
    );
}

fn lets_go_laid_out<S: FleetScene>() {
    lets_go_of_an_agent_that_leaves::<S>([1280.0, 800.0]);
}

/// Before the view has a size, the scene has nowhere to put anyone yet.
fn lets_go_unlaid<S: FleetScene>() {
    lets_go_of_an_agent_that_leaves::<S>([0.0, 0.0]);
}

#[test]
fn a_selection_that_leaves_the_fleet_is_let_go() {
    every_scene!(lets_go_laid_out);
    every_scene!(lets_go_unlaid);
}

fn night<S: FleetScene>(desk: &mut Desk) -> f32 {
    S::host(desk).scene.stage().nt
}
