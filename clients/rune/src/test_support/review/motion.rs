//! Required fixed-clock frames from the real phone gesture and control
//! exporters. Each carries a `.motion.json` naming its stage and frame.

use super::inventory::{Inventory, THEMES, g};

/// Stage and frame, at 60 frames a second.
pub(crate) type Frames = &'static [(&'static str, u32)];

const PANE: Frames = &[
    ("idle", 0),
    ("start", 1),
    ("first-axis", 2),
    ("mid-drag", 3),
    ("release", 4),
    ("release-plus-100ms", 10),
    ("settled", 100),
];
const ACCESSORY_RESIZE: Frames = &[("first", 1), ("middle", 6), ("settled", 60)];
const BATCHED_SWIPE: Frames = &[
    ("idle", 0),
    ("start", 1),
    ("release", 2),
    ("release-plus-100ms", 8),
    ("settled", 128),
];
/// A short let-go springs home, then a long one leaves. Stages that end like
/// another ("short-release", "release") are listed first, so a stem matches
/// its own.
pub(crate) const DISMISS: Frames = &[
    ("idle", 0),
    ("mid-drag", 1),
    ("short-release", 2),
    ("short-release-plus-100ms", 8),
    ("short-settled", 68),
    ("past-commit", 69),
    ("release", 70),
    ("release-plus-100ms", 76),
    ("release-plus-200ms", 82),
    ("settled", 136),
];
const DISMISS_GESTURES: [&str; 7] = [
    "sessions-left",
    "actions-down",
    "switcher-down",
    "inbox-down",
    "palette-down",
    "settings-back",
    "rename-down",
];
/// Every page coming and going by its own control, after the press.
const PAGE: Frames = &[
    ("idle", 0),
    ("commit", 1),
    ("plus-50ms", 3),
    ("plus-100ms", 6),
    ("plus-200ms", 12),
    ("settled", 60),
];
const PAGE_CHANGES: [&str; 17] = [
    "sessions-open",
    "sessions-close",
    "actions-open",
    "actions-close",
    "switcher-open",
    "switcher-to-sessions",
    "inbox-open",
    "inbox-close",
    "palette-open",
    "settings-open",
    "settings-push",
    "settings-pop",
    "settings-close",
    "rename-open",
    "find-open",
    "machines-open",
    "news-open",
];
pub(crate) const SWITCHER_SWIPE: Frames = &[
    ("idle", 0),
    ("mid-drag", 1),
    ("past-commit", 2),
    ("release", 3),
    ("release-plus-100ms", 9),
    ("settled", 63),
];

/// The table for a stem whose frames carry a fixed-clock `.motion.json`.
pub(crate) fn frames(stem: &str) -> Option<Frames> {
    [
        ("pane-motion-", PANE),
        ("accessory-resize-", ACCESSORY_RESIZE),
        ("batched-swipe-", BATCHED_SWIPE),
        ("dismiss-", DISMISS),
        ("motion-", PAGE),
        ("switcher-swipe-", SWITCHER_SWIPE),
    ]
    .into_iter()
    .find(|(prefix, _)| stem.starts_with(prefix))
    .map(|(_, frames)| frames)
}

/// The stage a stem ends with: the first listed that matches.
pub(crate) fn stage_of(stem: &str) -> Option<(&'static str, u32)> {
    frames(stem)?
        .iter()
        .copied()
        .find(|(stage, _)| stem.ends_with(&format!("-{stage}")))
}

pub(crate) fn batched_swipe() -> Inventory {
    let mut cases = Inventory::new();
    for theme in THEMES {
        for (w, h) in [(393, 852), (320, 568), (393, 480), (320, 340)] {
            for reduced in [false, true] {
                for (stage, _) in BATCHED_SWIPE {
                    let name = format!(
                        "navigation/batched-swipe-{theme}-{w}x{h}-2x-reduced-{reduced}-{stage}.png"
                    );
                    cases.insert(name, g(w, h, 2));
                }
            }
        }
    }
    cases
}

pub(crate) fn dismiss() -> Inventory {
    let mut cases = Inventory::new();
    for gesture in DISMISS_GESTURES {
        for theme in THEMES {
            for (w, h) in [(393, 852), (320, 568)] {
                for reduced in [false, true] {
                    for (stage, _) in DISMISS {
                        let name = format!(
                            "navigation/dismiss-{gesture}-{theme}-{w}x{h}-2x-reduced-{reduced}-{stage}.png"
                        );
                        cases.insert(name, g(w, h, 2));
                    }
                }
            }
        }
    }
    cases
}

pub(crate) fn page() -> Inventory {
    // Size, theme, Reduce Motion and text size of each case.
    let looks = [
        ((393, 852), "dark", false, "standard"),
        ((320, 568), "light", false, "standard"),
        ((393, 852), "dark", true, "standard"),
        ((320, 568), "dark", true, "ax5"),
    ];
    let mut cases = Inventory::new();
    for change in PAGE_CHANGES {
        for ((w, h), theme, reduced, text) in looks {
            for (stage, _) in PAGE {
                let name = format!(
                    "navigation/motion-{change}-{theme}-{w}x{h}-2x-{text}-reduced-{reduced}-{stage}.png"
                );
                cases.insert(name, g(w, h, 2));
            }
        }
    }
    cases
}

pub(crate) fn switcher_swipe() -> Inventory {
    let mut cases = Inventory::new();
    for ((w, h), theme) in [((393, 852), "dark"), ((320, 568), "light")] {
        for reduced in [false, true] {
            for (stage, _) in SWITCHER_SWIPE {
                let name = format!(
                    "navigation/switcher-swipe-{theme}-{w}x{h}-2x-reduced-{reduced}-{stage}.png"
                );
                cases.insert(name, g(w, h, 2));
            }
        }
    }
    cases
}

pub(crate) fn accessory_resize() -> Inventory {
    let mut cases = Inventory::new();
    for flow in ["", "settings-"] {
        for direction in ["grow", "shrink"] {
            for theme in THEMES {
                for (w, h) in [(320, 340), (393, 480)] {
                    for (stage, _) in ACCESSORY_RESIZE {
                        let name = format!(
                            "navigation/accessory-resize-{flow}{direction}-{theme}-{w}x{h}-2x-{stage}.png"
                        );
                        cases.insert(name, g(w, h, 2));
                    }
                }
            }
        }
    }
    cases
}

pub(crate) fn pane() -> Inventory {
    // Width, height, scale, native, keyboard, reduced.
    type View = (u32, u32, u32, bool, bool, bool);
    let small: View = (320, 568, 1, false, false, false);
    let mut scenarios: Vec<(&str, View)> = [
        small,
        (393, 852, 1, false, false, false),
        (393, 480, 2, true, false, false),
        (320, 340, 2, true, false, false),
    ]
    .into_iter()
    .map(|view| ("horizontal", view))
    .collect();
    scenarios
        .extend(["vertical", "cancel", "boundary", "reversal"].map(|gesture| (gesture, small)));
    scenarios.push(("horizontal", (320, 568, 1, false, true, false)));
    scenarios.push(("horizontal", (320, 568, 1, false, false, true)));
    let mut cases = Inventory::new();
    for (gesture, (w, h, s, native, keyboard, reduced)) in scenarios {
        for theme in THEMES {
            for (stage, _) in PANE {
                let name = format!(
                    "navigation/pane-motion-{gesture}-{theme}-{w}x{h}-{s}x-native-{native}-keyboard-{keyboard}-reduced-{reduced}-{stage}.png"
                );
                cases.insert(name, g(w, h, s));
            }
        }
    }
    cases
}
