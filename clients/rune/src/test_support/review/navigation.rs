//! The maintained navigation matrix: reading, focus, scrolling and motion.

use super::inventory::{Geometry, Inventory, THEMES, g};
use super::motion;

const TEXT: [&str; 2] = ["standard", "ax5"];
/// The phone sizes most sheets render at: width, height, native host.
const SHEETS: [(u32, u32, bool); 6] = [
    (320, 568, false),
    (393, 852, false),
    (320, 478, true),
    (393, 759, true),
    (320, 340, true),
    (393, 480, true),
];
/// Phone sizes with their scale: width, height, scale, native host.
const PHONES: [(u32, u32, u32, bool); 4] = [
    (393, 852, 1, false),
    (320, 568, 1, false),
    (393, 480, 2, true),
    (320, 340, 2, true),
];

/// Every navigation case.
pub(crate) fn inventory() -> Inventory {
    let mut cases = Inventory::new();
    let mut put = |name: String, geometry: Geometry| {
        cases.insert(format!("navigation/{name}.png"), geometry);
    };
    session_browser(&mut put);
    for (w, h, s, native) in [
        (320, 568, 2, false),
        (393, 852, 3, false),
        (320, 340, 2, true),
        (393, 480, 3, true),
    ] {
        put(format!("retina-{s}x-native-{native}-{}", w * s), g(w, h, s));
    }
    for state in [
        "quiet",
        "waiting",
        "split",
        "keyboard",
        "large-text",
        "empty",
    ] {
        for theme in THEMES {
            for (w, h, s, native) in [
                (393, 852, 1, false),
                (320, 568, 1, false),
                (393, 480, 2, true),
                (320, 340, 2, true),
            ] {
                put(
                    format!("header-{state}-{theme}-native-{native}-{s}x-{}", w * s),
                    g(w, h, s),
                );
            }
        }
    }
    connections(&mut put);
    opencode_launch(&mut put);
    native_keyboard(&mut put);
    sheets(&mut put);
    resource_titles(&mut put);
    for state in ["connections", "query-top", "query-bottom", "empty"] {
        for theme in THEMES {
            for (w, h, keyboard) in [(320, 478, 340), (393, 759, 480)] {
                let height = if state.starts_with("query-") {
                    keyboard
                } else {
                    h
                };
                put(format!("canvas-{state}-{theme}-{}", w * 2), g(w, height, 2));
            }
        }
    }
    for theme in THEMES {
        for state in ["top", "bottom"] {
            for (w, h) in [(320, 340), (393, 480)] {
                put(
                    format!("connections-keyboard-{theme}-{state}-{}", w * 2),
                    g(w, h, 2),
                );
            }
        }
    }
    states(&mut put);
    reconnect(&mut put);
    phone_flows(&mut put);
    for text in ["L", "XXL"] {
        for theme in THEMES {
            for state in ["sessions", "sessions-bottom", "actions"] {
                for (w, h, s) in [(402, 781, 3), (320, 478, 2)] {
                    put(
                        format!("native-{text}-{theme}-{state}-{}", w * s),
                        g(w, h, s),
                    );
                }
            }
        }
    }
    for motion in [
        motion::pane(),
        motion::batched_swipe(),
        motion::dismiss(),
        motion::page(),
        motion::switcher_swipe(),
        motion::accessory_resize(),
    ] {
        cases.extend(motion);
    }
    cases
}

fn session_browser(put: &mut impl FnMut(String, Geometry)) {
    for state in [
        "inventory",
        "folded",
        "scrolled",
        "matching",
        "search",
        "actions",
        "loading",
    ] {
        for theme in THEMES {
            for (w, h) in [(393, 852), (320, 568), (768, 1024)] {
                put(format!("{state}-{theme}-{w}"), g(w, h, 1));
            }
        }
    }
    for (w, h) in [(393, 852), (320, 568)] {
        put(format!("crowded-sessions-{w}"), g(w, h, 1));
        for state in ["pane", "session", "folded"] {
            for theme in THEMES {
                put(format!("menu-{state}-{theme}-{w}"), g(w, h, 1));
            }
        }
    }
}

fn resource_titles(put: &mut impl FnMut(String, Geometry)) {
    for (w, h, s, native) in PHONES {
        for theme in THEMES {
            for text in ["standard", "xxxl", "ax5"] {
                for stage in ["attention", "current", "next"] {
                    put(
                        format!(
                            "titles-{text}-{theme}-native-{native}-{stage}-{s}x-{}",
                            w * s
                        ),
                        g(w, h, s),
                    );
                }
            }
        }
    }
}

fn connections(put: &mut impl FnMut(String, Geometry)) {
    let views = [
        (393, 852, 1, false),
        (320, 568, 1, false),
        (393, 759, 2, true),
        (320, 478, 2, true),
    ];
    for case in ["ordinary", "long", "large"] {
        for theme in THEMES {
            for (w, h, s, native) in views {
                for state in ["", "-bottom", "-focused"] {
                    if case == "large" && state == "-focused" {
                        continue;
                    }
                    put(
                        format!(
                            "connections-{case}-{theme}-{s}x-native-{native}{state}-{}",
                            w * s
                        ),
                        g(w, h, s),
                    );
                }
            }
        }
    }
}

/// Session search, the actions sheet and terminal find.
fn sheets(put: &mut impl FnMut(String, Geometry)) {
    for state in [
        "matching",
        "no-match",
        "long",
        "blurred",
        "bottom",
        "recovery-focused",
    ] {
        for theme in THEMES {
            for text in TEXT {
                for (w, h, native) in SHEETS {
                    let stem = format!(
                        "session-search-{state}-{theme}-{text}-native-{native}-{w}x{h}-{}",
                        w * 2
                    );
                    put(stem, g(w, h, 2));
                }
            }
        }
    }
    let actions = [
        "top", "find", "rename", "machine", "news", "close", "back", "bottom", "disabled",
    ];
    for state in actions {
        for theme in THEMES {
            for text in TEXT {
                for (w, h, native) in SHEETS {
                    let stem = format!(
                        "actions-{state}-{theme}-{text}-native-{native}-{w}x{h}-2x-{}",
                        w * 2
                    );
                    put(stem, g(w, h, 2));
                }
            }
        }
    }
    for (w, h, native) in SHEETS {
        for state in [
            "empty",
            "matching",
            "no-match",
            "recovery-focused",
            "done-focused",
        ] {
            for theme in THEMES {
                for large in [false, true] {
                    let stem = format!(
                        "terminal-find-{state}-{theme}-large-{large}-phone-true-native-{native}-{w}x{h}-2x-{}",
                        w * 2
                    );
                    put(stem, g(w, h, 2));
                }
            }
        }
    }
}

/// The stage's waits and failures, the reconnect banner, and the phone's
/// secondary lists, from the real phone states exporter.
fn states(put: &mut impl FnMut(String, Geometry)) {
    const STAGE: [&str; 5] = [
        "opening",
        "connecting",
        "slow",
        "unreachable",
        "reconnecting",
    ];
    for state in STAGE
        .into_iter()
        .chain(["commands", "no-match", "machines"])
    {
        for theme in THEMES {
            for (w, h) in [(393, 852), (320, 568)] {
                put(
                    format!("states-{state}-{theme}-native-false-1x-{w}"),
                    g(w, h, 1),
                );
            }
        }
    }
    // The native host draws its own stage words, not the lists' sheets.
    for state in STAGE {
        for theme in THEMES {
            put(
                format!("states-{state}-{theme}-native-true-2x-786"),
                g(393, 480, 2),
            );
        }
    }
}

fn reconnect(put: &mut impl FnMut(String, Geometry)) {
    for (w, h, s, native) in PHONES {
        for state in ["reconnecting", "long", "pair", "update"] {
            for theme in THEMES {
                for large in [false, true] {
                    for phase in ["top", "bottom", "focused"] {
                        put(
                            format!(
                                "reconnect-{state}-{theme}-large-{large}-phone-true-native-{native}-{s}x-{phase}-{}",
                                w * s
                            ),
                            g(w, h, s),
                        );
                    }
                }
            }
        }
    }
}

/// The pane picker, the accessory bar and the composer.
fn phone_flows(put: &mut impl FnMut(String, Geometry)) {
    for theme in THEMES {
        for text in TEXT {
            for (w, h, s, native) in PHONES {
                for state in ["top", "focused", "bottom"] {
                    put(
                        format!("pane-picker-{theme}-{text}-{w}x{h}-{s}x-native-{native}-{state}"),
                        g(w, h, s),
                    );
                }
            }
        }
    }
    for flow in ["sessions", "settings"] {
        for text in ["standard", "ax2", "ax3", "ax5"] {
            for theme in THEMES {
                for (w, h, s, native) in PHONES {
                    for edge in ["leading", "trailing", "tab-revealed"] {
                        let stem = format!(
                            "accessory-{flow}-{text}-{theme}-native-{native}-{w}x{h}-{s}x-{edge}-{}",
                            w * s
                        );
                        put(stem, g(w, h, s));
                    }
                }
            }
        }
    }
    let composer = [
        "empty",
        "draft",
        "sending",
        "unknown",
        "unknown-bottom",
        "unknown-focused",
        "delivered",
    ];
    for theme in THEMES {
        for text in TEXT {
            for state in composer {
                for (w, h) in [(393, 852), (320, 568), (393, 480), (320, 340)] {
                    put(
                        format!("composer-{theme}-{text}-{state}-{w}x{h}-2x"),
                        g(w, h, 2),
                    );
                }
            }
        }
    }
}

fn native_keyboard(put: &mut impl FnMut(String, Geometry)) {
    for (w, h, scale) in [(393, 852, 1), (320, 568, 1), (393, 852, 2), (320, 568, 2)] {
        for theme in THEMES {
            for text in TEXT {
                for hardware in [false, true] {
                    for software in [false, true] {
                        put(
                            format!(
                                "native-keyboard-{theme}-{text}-hardware-{hardware}-software-{software}-{w}x{h}-{scale}x"
                            ),
                            g(w, h, scale),
                        );
                    }
                }
            }
        }
    }
}

fn opencode_launch(put: &mut impl FnMut(String, Geometry)) {
    for stem in [
        "phone-sessions-dark",
        "phone-sessions-light",
        "phone-sessions-large-text",
        "phone-sessions-keyboard",
        "phone-sessions-long-cwd-dark",
        "phone-palette-long-cwd-dark",
    ] {
        put(format!("opencode-launch-{stem}"), g(393, 852, 2));
    }
}

/// The exporter test that paints `navigation/stem`.
pub(crate) fn exporter(stem: &str) -> &'static str {
    const ACTIONS: [&str; 9] = [
        "top", "find", "rename", "machine", "news", "close", "back", "bottom", "disabled",
    ];
    if ACTIONS
        .iter()
        .any(|state| stem.starts_with(&format!("actions-{state}-")))
    {
        return "phone_actions_visual_review_frames";
    }
    let prefixes = [
        ("crowded-sessions-", "crowded_sessions_visual_review_frames"),
        ("menu-", "phone_session_menu_visual_review_frames"),
        ("opencode-launch-", "opencode_launch_visual_review_frames"),
        ("titles-", "phone_resource_titles_visual_review_frames"),
        ("terminal-find-", "terminal_find_visual_review_frames"),
        (
            "native-keyboard-",
            "phone_native_keyboard_visual_review_frames",
        ),
        ("native-", "phone_native_inventory_visual_review_frames"),
        ("batched-swipe-", "batched_swipe_visual_review_frames"),
        ("dismiss-", "dismiss_motion_visual_review_frames"),
        ("motion-", "page_motion_visual_review_frames"),
        ("switcher-swipe-", "switcher_swipe_visual_review_frames"),
        (
            "session-search-",
            "phone_session_search_visual_review_frames",
        ),
        ("canvas-", "phone_session_canvas_visual_review_frames"),
        ("reconnect-", "reconnect_feedback_visual_review_frames"),
        (
            "accessory-resize-",
            "phone_accessory_resize_visual_review_frames",
        ),
        ("accessory-", "phone_accessory_visual_review_frames"),
        (
            "connections-keyboard-",
            "phone_connections_keyboard_visual_review_frames",
        ),
        ("connections-", "phone_connections_visual_review_frames"),
        ("pane-motion-", "phone_pane_motion_visual_review_frames"),
        ("pane-picker-", "phone_pane_picker_visual_review_frames"),
        ("composer-", "phone_composer_visual_review_frames"),
        ("header-", "phone_header_visual_review_frames"),
        ("states-", "phone_states_visual_review_frames"),
        ("retina-", "retina_navigation_visual_review_frames"),
    ];
    prefixes
        .iter()
        .find(|(prefix, _)| stem.starts_with(prefix))
        .map_or("session_browser_visual_review_frames", |(_, exporter)| {
            exporter
        })
}
