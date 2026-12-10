//! What the server changes moves on its springs, as what a person does
//! does. Rune lands a commit no input in the window caused (a poll: a
//! split, a closed pane, a tab another client opened, a new sidebar row,
//! a question, a toast whose time is up) in one frame unless the poll
//! asks for motion, so `poll` asks here. The keyboard moving to another
//! pane (a close elsewhere, `phux focus`) arrives too: its rim moves.
//! What only prints is no arrival: output, a title, a bell, a clock
//! ticking in the inbox all land at once, so typing and a busy program
//! never set the window's springs going.

use rune::Tx;

use super::Desk;

/// How long a new connection's picture keeps coming in: its terminals,
/// then their arrangement, then the organization's rows.
const SETTLING: f64 = 1.0;

impl Desk {
    /// Animate this poll's commit when something arrived from outside the
    /// window. Not while a new connection's first picture settles
    /// (`connected` says one began this poll): that lands as it is. Not
    /// while reconnecting or a divider is dragged: the held picture and
    /// the drag's own moves must not spring toward new metadata.
    pub(crate) fn animate_arrivals(&mut self, arrived: bool, connected: bool, tx: &mut Tx) {
        if connected {
            self.link.settling_until = self.clock + SETTLING;
        }
        let settling = self.clock < self.link.settling_until;
        // The stage's waits and first picture fade on the window's clock,
        // settling or not: they never ask the commit for motion.
        self.tend_stage(tx);
        if arrived {
            self.note_row_order();
        }
        if arrived
            && !settling
            && self.connection.status == phux_client_runtime::control::Status::Attached
            && !self.connection.divider.dragging()
        {
            tx.animated();
        }
        self.land_drawn_tab(tx);
    }

    /// The app's clock moved, and nothing else: a test window's poll.
    #[cfg(test)]
    pub(crate) fn set_clock(&mut self, clock: f64) {
        self.clock = clock;
        self.link.set_clock(clock);
    }
}

#[cfg(test)]
mod tests {
    use crate::desk::Desk;
    use crate::desk::events::changes_resources;
    use phux_client_runtime::control::Event;
    use phux_protocol::ids::ResourceId;

    /// What only prints sets no spring going; a new shape does.
    #[test]
    fn only_a_new_shape_is_an_arrival() {
        let terminal_id = ResourceId::local(1);
        let printing = [
            Event::OutputStarted {
                terminal_id: terminal_id.clone(),
            },
            Event::OutputSettled {
                terminal_id: terminal_id.clone(),
            },
            Event::TitleChanged {
                terminal_id: terminal_id.clone(),
                title: "vim".into(),
            },
            Event::Bell { terminal_id },
        ];
        for event in &printing {
            assert!(!changes_resources(event), "{event:?}");
        }
        assert!(changes_resources(&Event::TopologyChanged));
    }

    /// An agent's new state changes what its row shows, so its mark
    /// crossfades as an arrival moves; saying the same again moves nothing.
    #[test]
    fn an_agents_new_state_is_an_arrival() {
        let replica = crate::test_support::terminal::Replica::new(80, 24, 1);
        let client = &replica.client;
        let mut desk = replica.window();
        let mut tx = rune::Tx::default();
        let _ = client.take_activity();
        let mut say = |state: &str| {
            let mut observation = client.take_activity();
            observation.events = vec![crate::test_support::server::agent(1, "claude", state)];
            desk.observe(client, observation, &mut tx).reshaped
        };
        assert!(say("working"), "an agent appears");
        assert!(say("blocked"), "it needs you");
        assert!(!say("blocked"), "it says so again");
    }

    /// A line typed in a plain shell runs and finishes a command: no news,
    /// so typing never sets the window's springs going.
    #[test]
    fn a_shell_command_is_no_arrival() {
        use phux_client_runtime::control::Event;
        let replica = crate::test_support::terminal::Replica::new(80, 24, 1);
        let client = &replica.client;
        let mut desk = replica.window();
        let mut tx = rune::Tx::default();
        let _ = client.take_activity();
        let terminal_id = phux_protocol::ids::ResourceId::local(1);
        for event in [
            Event::CommandStarted {
                terminal_id: terminal_id.clone(),
            },
            Event::CommandFinished {
                terminal_id,
                exit_code: Some(0),
            },
        ] {
            let mut observation = client.take_activity();
            observation.events = vec![event];
            let observed = desk.observe(client, observation, &mut tx);
            assert!(!observed.reshaped, "{observed:?}");
        }
    }
    use crate::test_support::drive::TICK;
    use rune::{El, Runtime, col};

    /// The probe: one row's height folded, ten open.
    fn view(d: &Desk, _: &mut rune::Cx<Desk>) -> El {
        let row = crate::ui::tokens_for(true, None).list.row_h;
        let rows = if d.sidebar_open { 10.0 } else { 1.0 };
        col().child(col().key("probe").w_full().h(row * rows))
    }

    /// A runtime that, as a window does, lands what no input caused.
    fn window() -> Runtime<Desk> {
        let spec = rune::AppSpec::new("arrivals", (200.0, 300.0), placeholder, view);
        let mut rt = rune::App::new(spec)
            .init(|| {
                let mut desk = crate::test_support::window();
                desk.connection.status = phux_client_runtime::control::Status::Attached;
                desk.sidebar_open = false;
                desk
            })
            .headless_runtime((200.0, 300.0), rune::Env::new(false, 1.0));
        rt.frame(0.0);
        rt
    }

    fn placeholder() -> Desk {
        crate::test_support::window()
    }

    /// The probe's height, in rows, a few frames after it grows to ten.
    fn grow(rt: &mut Runtime<Desk>, arrived: bool) -> f32 {
        rt.update(move |d, tx| {
            d.sidebar_open = true;
            d.animate_arrivals(arrived, false, tx);
        });
        rt.frame(TICK);
        rt.frame(TICK * 4.0);
        let row = crate::ui::tokens_for(true, None).list.row_h;
        rt.presented("probe").expect("probe").0[3] / row
    }

    #[test]
    fn what_arrives_from_the_server_moves_on_its_spring() {
        let mut rt = window();
        let mid = grow(&mut rt, true);
        assert!(mid > 1.05 && mid < 9.95, "mid-flight, was {mid} rows");
    }

    #[test]
    fn a_poll_with_nothing_arrived_lands_at_once() {
        let mut rt = window();
        assert!((grow(&mut rt, false) - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_reconnecting_windows_held_picture_lands_at_once() {
        let mut rt = window();
        rt.update(|d, _| {
            d.connection.status = phux_client_runtime::control::Status::Connecting;
        });
        assert!((grow(&mut rt, true) - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_new_connections_first_picture_lands_as_it_is() {
        let mut rt = window();
        rt.update(|d, tx| {
            d.clock = 5.0;
            d.animate_arrivals(false, true, tx);
        });
        rt.frame(TICK);
        rt.update(|d, _| d.clock = 5.5);
        assert!(
            (grow(&mut rt, true) - 10.0).abs() < 1e-3,
            "its arrangement too"
        );
        rt.update(|d, _| {
            d.clock = 6.5;
            d.sidebar_open = false;
        });
        rt.frame(1.0);
        let mid = grow(&mut rt, true);
        assert!(mid > 1.05 && mid < 9.95, "then news moves, was {mid} rows");
    }

    #[test]
    fn a_dragged_divider_is_never_lagged_by_a_spring() {
        let mut rt = window();
        rt.update(|d, _| d.connection.divider.held = Some((Vec::new(), 0.5)));
        rt.frame(TICK);
        assert!((grow(&mut rt, true) - 10.0).abs() < 1e-3);
    }
}
