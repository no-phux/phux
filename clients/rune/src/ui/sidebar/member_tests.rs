//! A split row's members, named so two of one name read apart.

use super::tests::listed;

/// Two panes of a split with one name are told apart by their place in
/// the tab, never by their ids (`@17 @18`).
#[test]
fn twin_split_members_number_the_task_instead_of_the_agent() -> Result<(), String> {
    let mut rt = listed(true);
    let topology = rt.state.connection.topology.as_ref().ok_or("a topology")?;
    let resources: Vec<_> = (topology.panes.iter().take(2))
        .map(|pane| pane.terminal_id.clone())
        .collect();
    let session = topology.panes[0].session_id;
    let keys: Vec<_> = (resources.iter())
        .map(crate::ui::element_keys::sidebar_member)
        .collect();
    rt.update(move |d, _| {
        if let Some(topology) = d.connection.topology.as_mut() {
            for pane in topology.panes.iter_mut().take(2) {
                pane.name = None;
                pane.title = Some("✳ Fix login".to_owned());
            }
        }
        d.connection.tabs.by_session.insert(
            session,
            vec![crate::desk::Tab {
                id: [1; 16],
                name: "1".to_owned(),
                resources,
                active: true,
                stacked: Vec::new(),
                locked: false,
            }],
        );
    });
    rt.frame(3.0);
    let captions: Vec<String> = (keys.iter())
        .map(|key| {
            (rt.elements().into_iter())
                .find(|e| e.text.is_some() && e.path.split('/').any(|part| part == key))
                .and_then(|e| e.text)
                .ok_or_else(|| format!("no caption under {key}"))
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(captions, ["Fix login 1", "Fix login 2"]);
    Ok(())
}

/// Panes stacked behind the one a tab shows are in its row, not beside it.
#[test]
fn stacked_panes_are_in_their_tabs_row() {
    use phux_protocol::ids::ResourceId;
    let rt = listed(true);
    let resources = rt.state.addressable();
    let rows: Vec<_> = resources.iter().collect();
    let tabs = [crate::desk::Tab {
        resources: vec![ResourceId::local(1)],
        stacked: vec![ResourceId::local(2), ResourceId::local(3)],
        ..crate::test_support::tab(1, true)
    }];
    let items = super::items::items(&tabs, &rows);
    let held: Vec<_> = items.iter().map(|item| item.members().len()).collect();
    assert_eq!(held.first(), Some(&3));
    assert_eq!(held.iter().sum::<usize>(), rows.len());
}
