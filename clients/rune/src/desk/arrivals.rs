//! What the server changes moves on its springs, as what a person does
//! does. Rune lands a commit no input in the window caused (a poll: a
//! split, a closed pane, a tab another client opened, a new sidebar row,
//! a question, a toast whose time is up) in one frame unless the poll
//! asks for motion, so `poll` asks here. The keyboard moving to another
//! pane (a close elsewhere, `phux focus`) arrives too: its rim moves.
//! Terminal output is not an arrival: the grid lands its cells at once
//! whatever the commit says.

use rune::Tx;

use super::Desk;

impl Desk {
    /// Animate this poll's commit when something arrived from outside the
    /// window, unless a divider is being dragged: the drag's own moves
    /// follow the pointer exactly, and a spring there would lag it.
    pub(crate) fn animate_arrivals(&self, arrived: bool, tx: &mut Tx) {
        if arrived && !self.connection.divider.dragging() {
            tx.animated();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::desk::Desk;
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
            d.animate_arrivals(arrived, tx);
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
    fn a_dragged_divider_is_never_lagged_by_a_spring() {
        let mut rt = window();
        rt.update(|d, _| d.connection.divider.held = Some((Vec::new(), 0.5)));
        rt.frame(TICK);
        assert!((grow(&mut rt, true) - 10.0).abs() < 1e-3);
    }
}
