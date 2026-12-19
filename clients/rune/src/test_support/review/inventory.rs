//! The maintained review matrix: every case a reviewer can count on, with
//! its logical size and scale. Extend it when adding a required exporter
//! case; additional frames are welcome, but cannot replace a maintained one.

use std::collections::BTreeMap;

use super::{motion, navigation};

/// Logical width, logical height and scale.
pub(crate) type Geometry = (f64, f64, f64);
/// Logical width and height.
type Size = (u32, u32);
/// Each required frame (`family/stem.png`) and its geometry.
pub(crate) type Inventory = BTreeMap<String, Geometry>;

pub(crate) const THEMES: [&str; 2] = ["dark", "light"];
/// The packaged families; `rune-snap` paints others that are not reviewed.
pub(crate) const FAMILIES: [&str; 6] = [
    "inbox",
    "settings",
    "navigation",
    "palette",
    "resources",
    "terminal",
];

/// Whole-number geometry.
pub(crate) fn g(width: u32, height: u32, scale: u32) -> Geometry {
    (f64::from(width), f64::from(height), f64::from(scale))
}

/// The six forms Settings and its flows render at: name, size and scale.
const FORMS: [(&str, u32, u32, u32); 6] = [
    ("desktop", 1100, 720, 1),
    ("desktop-min", 640, 360, 1),
    ("phone", 393, 852, 1),
    ("small", 320, 568, 1),
    ("native", 393, 480, 2),
    ("native-small", 320, 340, 2),
];
const TEXT: [&str; 2] = ["standard", "ax5"];

/// Every maintained case.
pub(crate) fn required() -> Inventory {
    let mut cases = inbox();
    cases.extend(settings());
    cases.extend(navigation::inventory());
    cases.extend(palette());
    cases.insert("resources/mixed.png".to_owned(), g(800, 600, 1));
    cases.extend(terminal());
    cases
}

/// The terminal grid over each VT torture screen (`grid::review`), in each
/// of its themes, at 1x and 2x.
pub(crate) fn terminal() -> Inventory {
    use crate::grid::review::{FAMILY, SCALES, THEMES, VIEWPORT, names};
    let mut cases = Inventory::new();
    for name in names() {
        for theme in THEMES {
            for scale in SCALES {
                let (w, h) = (u32::from(VIEWPORT.0), u32::from(VIEWPORT.1));
                cases.insert(
                    format!("{FAMILY}/{name}-{theme}-{scale}x.png"),
                    g(w, h, u32::from(scale)),
                );
            }
        }
    }
    cases
}

pub(crate) fn inbox() -> Inventory {
    const VIEWPORTS: [(&str, u32, u32, u32); 7] = [
        ("desktop", 1100, 720, 1),
        ("desktop", 640, 360, 1),
        ("desktop", 520, 360, 1),
        ("phone", 393, 852, 1),
        ("phone", 320, 568, 1),
        ("phone", 393, 852, 2),
        ("phone", 320, 568, 2),
    ];
    const STATES: [&str; 11] = [
        "question",
        "reply",
        "approval",
        "empty",
        "scrolled",
        "sending",
        "delivered",
        "refused",
        "unknown",
        "new-draft",
        "other-question",
    ];
    let mut cases = Inventory::new();
    for (form, w, h, s) in VIEWPORTS {
        for state in STATES {
            for theme in THEMES {
                cases.insert(
                    format!("inbox/{form}-{state}-{theme}-{w}x{h}-{s}x.png"),
                    g(w, h, s),
                );
            }
        }
    }
    // Notice states and the sizes each renders at.
    let notices: [(&[&str], &[Size]); 4] = [
        (&["native-reply"], &[(393, 420), (320, 280)]),
        (&STATES[5..], &[(393, 420), (320, 280)]),
        (&["inline", "inline-no-choices"], &[(393, 852), (320, 568)]),
        (
            &["acp-select", "acp-ask", "acp-form", "acp-input"],
            &[(393, 852), (320, 568), (320, 280)],
        ),
    ];
    for (states, sizes) in notices {
        for state in states {
            for theme in THEMES {
                for &(w, h) in sizes {
                    cases.insert(
                        format!("inbox/phone-{state}-{theme}-{w}x{h}-1x.png"),
                        g(w, h, 1),
                    );
                }
            }
        }
    }
    cases.extend(acp_form());
    cases.extend(ask_owner());
    cases
}

/// Supported choice-only Cursor asks; reduced 2x is not `UIKit` IME proof.
pub(crate) fn ask_owner() -> Inventory {
    let mut cases = Inventory::new();
    for (form, w, h, s) in FORMS {
        for theme in THEMES {
            for stage in ["a-open", "a-selected", "b-open", "b-selected", "a-return"] {
                cases.insert(
                    format!("inbox/acp-ask-owner-{form}-{theme}-{stage}-{w}x{h}-{s}x.png"),
                    g(w, h, s),
                );
            }
        }
    }
    cases
}

/// The selected ACP form flow, matched to `phone_tests/form/render.rs`.
pub(crate) fn acp_form() -> Inventory {
    // Form, width, height, height with the keyboard up, scale.
    const PHONES: [(&str, u32, u32, u32, u32); 4] = [
        ("phone", 393, 852, 852, 1),
        ("small", 320, 568, 568, 1),
        ("native", 393, 759, 480, 2),
        ("native-small", 320, 478, 340, 2),
    ];
    const CONTENTS: [&str; 2] = ["ordinary", "long"];
    let mut cases = Inventory::new();
    let mut case = |form: &str, content: &str, text: &str, theme: &str, stage: &str, (w, h, s)| {
        cases.insert(
            format!("inbox/acp-form-{form}-{content}-{text}-{theme}-{stage}-{w}x{h}-{s}x.png"),
            g(w, h, s),
        );
    };
    for (form, w, h, editing, s) in PHONES {
        for content in CONTENTS {
            for text in TEXT {
                for theme in THEMES {
                    let mut stages = vec![
                        ("top", h),
                        ("field-focus", editing),
                        ("final-action", editing),
                    ];
                    if s == 2 {
                        stages.push(("submit-revealed", editing));
                        let extra = if content == "long" {
                            ("field-heading", editing)
                        } else {
                            ("selected", h)
                        };
                        stages.push(extra);
                    }
                    for (stage, height) in stages {
                        case(form, content, text, theme, stage, (w, height, s));
                    }
                }
            }
        }
    }
    for (form, w, h) in [("desktop", 1100, 720), ("desktop-min", 640, 360)] {
        for content in CONTENTS {
            for theme in THEMES {
                for stage in ["top", "final-action"] {
                    case(form, content, "standard", theme, stage, (w, h, 1));
                }
            }
        }
    }
    for (form, w, _, editing, s) in &PHONES[2..] {
        for theme in THEMES {
            for stage in ["held", "error"] {
                case(form, "ordinary", "ax5", theme, stage, (*w, *editing, *s));
            }
        }
    }
    cases
}

pub(crate) fn settings() -> Inventory {
    const VIEWPORTS: [(&str, u32, u32); 4] = [
        ("desktop", 1100, 720),
        ("desktop-min", 640, 360),
        ("phone", 393, 852),
        ("small", 320, 568),
    ];
    let mut cases = Inventory::new();
    let narrow = ("desktop-narrow", 520, 360);
    for (form, w, h) in VIEWPORTS.into_iter().chain([narrow]) {
        for suffix in [
            "",
            "-terminal",
            "-updates",
            "-dark",
            "-typed-search",
            "-no-match",
        ] {
            cases.insert(format!("settings/{form}{suffix}.png"), g(w, h, 1));
        }
    }
    for (form, w, h) in VIEWPORTS[..2].iter().copied().chain([narrow]) {
        cases.insert(format!("settings/{form}-about-revealed.png"), g(w, h, 1));
    }
    for (form, w, h) in &VIEWPORTS[2..] {
        for state in ["before", "chooser", "cancel", "accepted"] {
            cases.insert(
                format!("settings/{form}-appearance-{state}.png"),
                g(*w, *h, 1),
            );
        }
    }
    for (form, w, h, s) in FORMS {
        let size_controls: &[&str] = if form.starts_with("desktop") {
            &["text-bigger", "interface-bigger"]
        } else {
            &["text-bigger"]
        };
        for theme in THEMES {
            for text in TEXT {
                for control in size_controls {
                    let name = format!("settings/size-{form}-{theme}-{text}-{control}-{s}x.png");
                    cases.insert(name, g(w, h, s));
                }
                // The selected Theme flow: integrated text scales and real
                // palette round trips.
                for state in [
                    "revealed",
                    "heading",
                    "search",
                    "chooser",
                    "cancelled",
                    "accepted",
                ] {
                    let name = format!("settings/theme-{form}-{theme}-{text}-{state}-{s}x.png");
                    cases.insert(name, g(w, h, s));
                }
            }
        }
    }
    cases.extend(machine_colour());
    cases.extend(machine_picker_host());
    cases.extend(machine_retry());
    cases.extend(machine_setup());
    cases.extend(machine_checklist());
    cases
}

/// The checklist's open, readable feedback/command and action stages.
pub(crate) fn machine_checklist() -> Inventory {
    let mut cases = Inventory::new();
    for (form, w, h, s) in FORMS {
        for theme in THEMES {
            for text in TEXT {
                for stage in [
                    "open",
                    "heading-revealed",
                    "title-revealed",
                    "command-revealed",
                    "copied",
                    "action-revealed",
                ] {
                    cases.insert(
                        format!(
                            "settings/machine-checklist-{form}-{theme}-{text}-{stage}-{s}x.png"
                        ),
                        g(w, h, s),
                    );
                }
            }
        }
    }
    cases
}

pub(crate) fn machine_setup() -> Inventory {
    let forms = [
        ("desktop", 1100, 720, 1),
        ("desktop-min", 640, 360, 1),
        ("phone", 393, 852, 1),
        ("small", 320, 568, 1),
        ("native-keyboard", 393, 480, 2),
        ("native-small-keyboard", 320, 340, 2),
    ];
    let mut cases = Inventory::new();
    for (form, w, h, s) in forms {
        for theme in THEMES {
            for state in ["empty", "ready", "pending"] {
                cases.insert(
                    format!("settings/machine-setup-{form}-{state}-{theme}-{s}x.png"),
                    g(w, h, s),
                );
            }
        }
    }
    cases
}

pub(crate) fn machine_colour() -> Inventory {
    let forms = [
        ("desktop", 1100, 720, 1),
        ("desktop-min", 640, 360, 1),
        ("desktop-narrow", 520, 360, 1),
        ("phone", 393, 852, 1),
        ("small", 320, 568, 1),
        ("phone", 393, 852, 2),
        ("small", 320, 568, 2),
    ];
    let mut cases = Inventory::new();
    for (form, w, h, s) in forms {
        let states: &[&str] = if form.starts_with("desktop") {
            &["ordinary"]
        } else {
            &["ordinary", "large", "keyboard", "large-keyboard"]
        };
        for state in states {
            for theme in THEMES {
                for focus in ["", "-focused"] {
                    let name =
                        format!("settings/machine-colour-{form}-{state}-{theme}-{s}x{focus}.png");
                    cases.insert(name, g(w, h, s));
                }
            }
        }
    }
    cases
}

pub(crate) fn machine_picker_host() -> Inventory {
    let forms = [
        ("desktop", 1100, 720, 1),
        ("phone", 393, 852, 1),
        ("small", 320, 568, 1),
        ("phone", 393, 852, 2),
        ("native", 393, 480, 2),
        ("native-small", 320, 340, 2),
    ];
    let mut cases = Inventory::new();
    for (form, w, h, scale) in forms {
        for theme in THEMES {
            for large in [false, true] {
                for focus in ["", "-focused"] {
                    cases.insert(
                        format!(
                            "settings/machine-picker-host-{form}-{theme}-large-{large}-{scale}x{focus}.png"
                        ),
                        g(w, h, scale),
                    );
                }
            }
        }
    }
    cases
}

pub(crate) fn machine_retry() -> Inventory {
    let sizes = [
        (320, 568, false),
        (393, 852, false),
        (320, 340, true),
        (393, 480, true),
    ];
    let mut cases = Inventory::new();
    for (w, h, native) in sizes {
        for theme in THEMES {
            for large in [false, true] {
                for remote in [false, true] {
                    let phases: &[&str] = if remote {
                        &["", "-focused", "-confirm", "-keep", "-remove"]
                    } else {
                        &["", "-focused"]
                    };
                    for phase in phases {
                        let stem = format!(
                            "machine-retry-{w}x{h}-native-{native}-{theme}-large-{large}-remote-{remote}-2x{phase}"
                        );
                        cases.insert(format!("settings/{stem}.png"), g(w, h, 2));
                    }
                }
            }
        }
    }
    cases
}

/// The command palette's frames (`palette_visual_review_frames`), all 2x.
pub(crate) fn palette() -> Inventory {
    const WINDOWS: [(&str, u32, u32); 4] = [
        ("desktop", 1100, 720),
        ("desktop", 640, 360),
        ("phone", 393, 852),
        ("phone", 320, 568),
    ];
    let mut cases = Inventory::new();
    for (form, w, h) in WINDOWS {
        for state in ["empty", "typed", "no-match", "themes", "sessions"] {
            for theme in THEMES {
                cases.insert(
                    format!("palette/{form}-{w}x{h}-{state}-{theme}.png"),
                    g(w, h, 2),
                );
            }
        }
    }
    for (form, w, h) in &WINDOWS[2..] {
        for state in ["empty", "typed"] {
            for variant in ["keyboard", "largest"] {
                for theme in THEMES {
                    let name = format!("palette/{form}-{w}x{h}-{state}-{variant}-{theme}.png");
                    cases.insert(name, g(*w, *h, 2));
                }
            }
        }
    }
    for (w, h) in [(393, 759), (320, 478), (393, 480), (320, 340)] {
        for state in ["empty", "typed", "bottom", "focused"] {
            for text in TEXT {
                for theme in THEMES {
                    let name = format!("palette/native-{w}x{h}-{state}-{text}-{theme}.png");
                    cases.insert(name, g(w, h, 2));
                }
            }
        }
    }
    cases
}

/// The exporter test that paints `family/stem`.
pub(crate) fn exporter_for(family: &str, stem: &str) -> &'static str {
    match family {
        "settings" => settings_exporter(stem),
        "navigation" => navigation::exporter(stem),
        "inbox" if stem.starts_with("acp-ask-owner-") => "acp_ask_owner_visual_review_frames",
        "inbox" if stem.starts_with("acp-form-") => "acp_form_visual_review_frames",
        "inbox" if stem.starts_with("phone-acp-") => "phone_acp_visual_review_frames",
        "inbox" => "phone_inbox_visual_review_frames",
        "palette" => "palette_visual_review_frames",
        "terminal" => "terminal_rendering_visual_review_frames",
        _ => "native_resources_visual_review_frames",
    }
}

fn settings_exporter(stem: &str) -> &'static str {
    let prefixes = [
        (
            "machine-checklist-",
            "machine_checklist_visual_review_frames",
        ),
        ("machine-setup-", "machine_setup_visual_review_frames"),
        ("machine-colour-", "machine_colour_visual_review_frames"),
        (
            "machine-picker-host-",
            "machine_picker_host_visual_review_frames",
        ),
        ("machine-retry-", "machine_retry_visual_review_frames"),
        ("size-", "settings_size_visual_review_frames"),
        ("theme-", "settings_theme_visual_review_frames"),
    ];
    if let Some((_, exporter)) = prefixes.iter().find(|(prefix, _)| stem.starts_with(prefix)) {
        return exporter;
    }
    if stem.contains("-appearance-") {
        return "settings_appearance_visual_review_frames";
    }
    "settings_native_visual_review_frames"
}

/// The fixed-clock frame table a motion stem's stages come from, if any.
pub(crate) fn motion_frames(stem: &str) -> Option<&'static [(&'static str, u32)]> {
    motion::frames(stem)
}
