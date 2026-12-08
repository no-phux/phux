//! A closed tab's undo toast, and a renamed tab given its automatic name
//! back.

use super::*;

/// The front reopen toast: its id and words.
fn reopen_toast(rt: &Runtime<Desk>) -> Option<(u64, String)> {
    (rt.state.toasts().entries().iter())
        .find(|e| e.options.action.is_some_and(|(label, _)| label == "Reopen"))
        .map(|e| (e.id, e.options.text.clone()))
}

/// Where the tab holding `n` stands in the strip.
fn tab_of(rt: &Runtime<Desk>, n: u32) -> Option<usize> {
    let tabs = &rt.state.connection.tabs.list;
    tabs.iter().position(|tab| tab.resources.contains(&id(n)))
}

#[test]
fn closing_a_tab_offers_reopen_until_grace_ends() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    let (_, words) = reopen_toast(&rt).expect("the tab is offered back");
    assert_eq!(words, "Closed 'other'");
    assert_eq!(
        rt.state.toasts().entries()[0].options.chord,
        Some(crate::keys::Shortcut::ReopenClosedTab),
        "its button shows the reopen chord"
    );
    rt.update(|d, tx| {
        d.poll(29.0, tx);
    });
    let (toast, _) = reopen_toast(&rt).expect("still offered within the grace");
    rt.update(|d, _| d.take_offer_of(toast));
    step(&mut rt);
    assert!(!rt.state.recently_closed(&id(3)));
    assert_eq!(tab_of(&rt, 3), Some(1), "back where it stood");
    assert!(reopen_toast(&rt).is_none());
}

#[test]
fn the_reopen_toast_goes_with_the_grace_even_held_open() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    rt.update(|d, _| d.pin_toasts());
    assert!(reopen_toast(&rt).is_some());
    let late = 1.0 + crate::desk::tabs::GRACE + 1.0;
    rt.update(|d, tx| {
        d.poll(late, tx);
    });
    assert!(!rt.state.recently_closed(&id(3)));
    assert!(reopen_toast(&rt).is_none(), "no button to a closed tab");
}

#[test]
fn the_reopen_chord_takes_the_toast_down_too() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    step(&mut rt);
    assert!(reopen_toast(&rt).is_none());
}

/// The arrangement the window sent last.
fn arrangement(client: &Client) -> Option<phux_protocol::wire::frame::ArrangementDoc> {
    sent_commands(client)
        .into_iter()
        .filter_map(|command| match command {
            Command::ArrangementReplace { document, .. } => Some(document),
            _ => None,
        })
        .last()
}

#[test]
fn empty_tab_rename_restores_automatic_title() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| d.rename_tab(1));
    assert_eq!(
        rt.state.connection.tabs.rename_field.text, "other",
        "a given name opens in the field"
    );
    outbound(&client);
    rt.update(|d, tx| {
        d.connection.tabs.rename_field = rune::TextEdit::new(String::new());
        d.submit_rename(tx);
    });
    let sent = arrangement(&client).expect("the rename is written");
    // No name on the wire is the server's automatic one, which the strip
    // shows as the pane's name (`Tab::given_name`).
    assert_eq!(sent.groups[1].name, None, "no name of its own");
    assert_eq!(sent.groups.len(), 2, "nothing else changed");
}
