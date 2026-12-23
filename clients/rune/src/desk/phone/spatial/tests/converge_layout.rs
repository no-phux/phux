//! A pane is only ever sized from a rect of the layout on screen
//! (`desk::frame::measure`, `desk::frame::awaited`).

use phux_client_runtime::Client;
use rune::Runtime;

use super::converge::{desktop, frames, sent_for, step};
use super::refit::resizes;
use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn fit_of(rt: &Runtime<Desk>, n: u32) -> Result<(ResourceId, u16, u16), &'static str> {
    let area = rt.state.pane_area(&id(n)).ok_or("the pane has no rect")?;
    let (cols, rows) = rt.state.metrics().fit(area);
    Ok((id(n), cols, rows))
}

/// The sizes this window sent are forgotten, as when a hold on them lifts
/// or the connection comes back: every pane is to be sized again.
fn forget_fits(desk: &mut Desk) {
    desk.connection.fitted.clear();
}

/// A desktop window wide enough to dock its sidebar, polling, at rest.
fn wide_desktop() -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture_wide();
    rt.poll = Some(Desk::poll);
    frames(&mut rt, 4);
    resizes(&client);
    (client, rt)
}

#[test]
fn a_pane_laid_out_before_its_view_is_sized_when_the_view_arrives() -> Outcome {
    let (client, mut rt) = desktop();
    // Pane 2's view is gone and on its way again, as on a first visit or
    // a reconnect; its card stays mounted and is not measured again.
    rt.update(|desk, _| {
        desk.connection.others.remove(&id(2));
        desk.connection.fitted.remove(&id(2));
        desk.fit_now();
    });
    assert!(rt.state.view_of(&id(2)).is_none());
    assert!(
        rt.state.pane_area(&id(2)).is_some(),
        "the layout holds it: its rect stays"
    );
    assert!(sent_for(&client, 2).is_empty(), "nothing to size yet");
    frames(&mut rt, 4);
    assert!(rt.state.view_of(&id(2)).is_some(), "the view arrived");
    assert_eq!(sent_for(&client, 2), [fit_of(&rt, 2)?]);
    Ok(())
}

#[test]
fn a_pane_of_another_tab_is_sized_as_its_tab_comes_on_screen() -> Outcome {
    let (client, mut rt) = desktop();
    assert_eq!(rt.state.last_fit(&id(5)), None, "not on screen: not sized");
    rt.update(|desk, _| desk.select_tab(1));
    frames(&mut rt, 6);
    assert_eq!(rt.state.shown_resource(), Some(&id(5)));
    assert_eq!(sent_for(&client, 5), [fit_of(&rt, 5)?], "with no input");
    Ok(())
}

#[test]
fn a_stage_that_changes_width_sizes_no_pane_from_the_rect_before() -> Outcome {
    let (client, mut rt) = wide_desktop();
    assert!(rt.state.sidebar_docked());
    let before = fit_of(&rt, 1)?;
    // The sidebar folds, the same tree in a wider stage, in the poll that
    // has every size to send.
    rt.update(|desk, _| {
        desk.set_sidebar_open(false);
        forget_fits(desk);
    });
    frames(&mut rt, 6);
    let after = fit_of(&rt, 1)?;
    assert!(
        after.1 > before.1,
        "a wider pane: {before:?} then {after:?}"
    );
    for n in 1..=3 {
        assert_eq!(
            sent_for_all(&client, n),
            [fit_of(&rt, n)?],
            "pane {n}: once, at the rect on screen"
        );
    }
    Ok(())
}

thread_local! {
    static SENT: std::cell::RefCell<Vec<(ResourceId, u16, u16)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// [`sent_for`] over one drain shared by several panes.
fn sent_for_all(client: &Client, n: u32) -> Vec<(ResourceId, u16, u16)> {
    SENT.with_borrow_mut(|sent| {
        sent.extend(resizes(client));
        sent.iter()
            .filter(|(pane, ..)| *pane == id(n))
            .cloned()
            .collect()
    })
}

#[test]
fn a_rect_reported_after_the_stage_changed_is_not_fitted() -> Outcome {
    let (client, mut rt) = wide_desktop();
    let old = rt.state.pane_area(&id(1)).ok_or("laid out")?;
    // The frame whose poll changes the stage, and after that poll a
    // report still on its way from the layout before it.
    rt.update(|desk, _| {
        desk.set_sidebar_open(false);
        forget_fits(desk);
    });
    rt.frame(0.05);
    rt.update(|desk, _| desk.laid_out(id(1), [0.0, 0.0, old[0], old[1]]));
    assert!(
        resizes(&client).is_empty(),
        "measured in a layout that is gone"
    );
    frames(&mut rt, 6);
    assert_eq!(sent_for(&client, 1), [fit_of(&rt, 1)?]);
    Ok(())
}

#[test]
fn a_session_whose_arrangement_is_not_named_yet_is_not_sized_to_the_whole_stage() -> Outcome {
    // A new connection: the attach lists the session, and the server has
    // not said yet that it has an arrangement.
    let (client, mut rt, request) = fixture_awaiting_organization();
    for _ in 0..3 {
        step(&mut rt, 0.01);
    }
    assert_eq!(rt.state.connection.layout, Some(LayoutNode::Leaf(id(1))));
    let stage = rt
        .state
        .pane_area(&id(1))
        .ok_or("the stand-in is laid out")?;
    assert_eq!(
        rt.state.last_fit(&id(1)),
        None,
        "the whole stage is not this pane's size"
    );
    assert!(resizes(&client).is_empty());

    organize(&client, request);
    step(&mut rt, 0.01);
    install(&client, &doc(), 1);
    rt.poll = Some(Desk::poll);
    frames(&mut rt, 6);
    let tile = fit_of(&rt, 1)?;
    assert!(rt.state.pane_area(&id(1)).ok_or("its tile")?[0] < stage[0]);
    assert_eq!(sent_for(&client, 1), [tile], "sized once, at its tile");
    Ok(())
}

#[test]
fn the_wait_for_an_arrangement_starts_when_there_is_a_pane_to_size() -> Outcome {
    use crate::desk::frame::awaited::ARRANGEMENT_WAIT;
    let (client, mut rt) = fixture_awaiting_arrangement();
    let stage = rt.state.pane_area(&id(1)).ok_or("laid out")?;
    // A slow link: the session is known long before its pane can be sized.
    rt.update(|desk, _| {
        desk.connection.areas.remove(&id(1));
        desk.forget_arrangement_wait();
    });
    step(&mut rt, 0.01);
    step(&mut rt, 2.0 * ARRANGEMENT_WAIT);
    rt.update(|desk, _| desk.laid_out(id(1), [0.0, 0.0, stage[0], stage[1]]));
    assert!(
        resizes(&client).is_empty(),
        "the arrangement has its whole wait from here"
    );
    step(&mut rt, ARRANGEMENT_WAIT);
    assert_eq!(sent_for(&client, 1), [fit_of(&rt, 1)?], "and no longer");
    Ok(())
}
