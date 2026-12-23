//! Visible help, search and assistive text describe the same form.
use super::*;
use crate::ui::keyed;

fn appearance(phone: bool) -> Runtime<Desk> {
    let mut rt = runtime((393.0, 852.0), phone);
    rt.update(|d, tx| {
        d.settings_category(Category::Appearance);
        tx.instant();
    });
    rt.frame(1.0);
    rt
}

#[test]
fn appearance_help_describes_this_form_in_text_accessibility_and_search() {
    for phone in [false, true] {
        let mut rt = appearance(phone);
        let cases = if phone {
            [
                (
                    "settings-theme",
                    "Tap a theme to keep it. Cancel restores the previous theme.",
                    "tap",
                ),
                (
                    "set-session-actions",
                    "Show New pane beside expanded sessions. The session menu always includes it.",
                    "expanded",
                ),
                (
                    "set-session-indicators",
                    "Show the current session's position. Attention and current-pane marks always stay visible.",
                    "position",
                ),
            ]
        } else {
            [
                (
                    "settings-theme",
                    "System, built-in and local themes. Preview live, Return to keep, Escape to restore.",
                    "escape",
                ),
                (
                    "set-session-actions",
                    "Keep New pane and Close session visible in the sidebar. Turn off to show them on hover; menus still offer every action.",
                    "hover",
                ),
                (
                    "set-session-indicators",
                    "Show pane counts in session headings. Attention and current-pane marks always stay visible.",
                    "headings",
                ),
            ]
        };
        for (key, detail, query) in cases {
            rt.update(|d, tx| {
                d.clear_settings_search(tx);
                tx.scroll_into_view(key);
                tx.instant();
            });
            rt.frame(1.0);
            rt.frame(1.0);
            let tree = rt.accessibility_json();
            let node = keyed(&tree, key).unwrap();
            assert_eq!(node["description"], detail);
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.text.as_deref() == Some(detail))
            );
            assert!(rt.accessibility_action("settings-query", Action::Focus, None));
            rt.key(crate::keys::plain(Key::Text(query.into())));
            rt.frame(1.0);
            assert!(
                rt.find(key).is_some(),
                "{key} is searchable by its visible help"
            );
        }
    }
}

#[test]
fn contextual_help_preserves_session_switches_and_their_state() {
    for phone in [false, true] {
        let mut rt = appearance(phone);
        for key in ["set-session-actions", "set-session-indicators"] {
            let mut before = rt.state.settings.clone();
            if key == "set-session-actions" {
                // Toggling back makes the form's default an explicit choice.
                before.session_actions = Some(rt.state.session_actions());
            }
            rt.update(|_, tx| {
                tx.scroll_into_view(key);
                tx.instant();
            });
            rt.frame(1.0);
            rt.frame(1.0);
            let tree = rt.accessibility_json();
            let node = keyed(&tree, key).unwrap();
            assert_eq!(node["role"], "switch");
            assert!(
                node["description"]
                    .as_str()
                    .unwrap()
                    .contains("always stay visible")
                    || key == "set-session-actions"
            );
            assert!(rt.accessibility_action(key, Action::Click, None));
            rt.frame(1.0);
            assert_ne!(rt.state.settings, before);
            assert!(rt.accessibility_action(key, Action::Click, None));
            rt.frame(1.0);
            assert_eq!(rt.state.settings, before);
        }
    }
}
