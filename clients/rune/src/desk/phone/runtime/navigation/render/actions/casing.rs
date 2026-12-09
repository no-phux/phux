//! One casing for command names: each Pane actions row says its command
//! exactly as the phone's palette lists it, in sentence case.
use super::*;
use crate::keys::Shortcut;
use crate::palette::Target;

#[test]
fn pane_actions_name_each_command_as_the_palette_does() {
    for native in [false, true] {
        let (_, rt) = scene((393, 852), native, TEXT[0].1, false);
        let palette: Vec<(Shortcut, String)> = (rt.state.palette_hits().into_iter())
            .filter_map(|hit| match hit.item.target {
                Target::Action(action) => Some((action, hit.item.title)),
                _ => None,
            })
            .collect();
        let mut compared = 0;
        for element in rt.elements() {
            let Some(name) = (element.key.as_deref()).and_then(|k| k.strip_prefix("phone-action-"))
            else {
                continue;
            };
            let Some((_, title)) = palette
                .iter()
                .find(|(action, _)| format!("{action:?}") == name)
            else {
                continue;
            };
            assert_eq!(
                element.label.as_deref(),
                Some(title.as_str()),
                "native {native}"
            );
            compared += 1;
        }
        assert!(compared >= 10, "compared only {compared} actions");
    }
}
