//! A split row's members, named so two of one name read apart.

use super::tests::listed;

/// Two panes of a split with one name are told apart by their place in
/// the tab, never by their ids (`@17 @18`).
#[test]
fn twin_split_members_are_numbered_not_ids() -> Result<(), String> {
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
        d.activities = crate::activity::Activities::default();
        if let Some(topology) = d.connection.topology.as_mut() {
            for pane in topology.panes.iter_mut().take(2) {
                pane.name = Some("zsh".to_owned());
            }
        }
        d.connection.tabs.by_session.insert(
            session,
            vec![crate::desk::Tab {
                id: [1; 16],
                name: "1".to_owned(),
                resources,
                active: true,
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
    assert_eq!(captions, ["zsh 1", "zsh 2"]);
    Ok(())
}
