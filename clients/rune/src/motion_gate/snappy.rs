//! What Snappy (`[rune] motion = "snappy"`) is allowed beyond the house
//! springs, when the gate runs with `MOTION_GATE_STYLE=snappy`.
//!
//! Snappy runs every spring at `ui::tokens::motion::SNAPPY` of its length
//! with the same bounce, so nothing it moves may overshoot, cut a fade
//! short or never settle: those rules hold as for the house. What a
//! quicker spring does do is cover more ground per frame, and the jerk and
//! fade-snap rules count per-frame steps against the house's pace. Each
//! row says where that shows; the house cells stay held to them.

use rune::motion_gate::AllowRow;

/// Read before the surfaces' rows: a finding takes the first row that
/// matches, so these take the quicker springs' extra steps first.
pub(super) fn allow() -> Vec<AllowRow> {
    vec![
        AllowRow::new(
            "jerk",
            "split-[]/pane-",
            "panes/",
            "a pane resizing on the quicker stage spring (`motion::stage`) \
             takes more of its steps past the jerk step than the house's \
             already do; it lands on the frame count the spring sets, \
             without overshoot (`panes/title-arrives`' split among them)",
        )
        .max(58),
        AllowRow::new(
            "jerk",
            "/inbox",
            "inbox/open-close",
            "the Inbox drawer slides out on the quicker drawer spring: its \
             last steps speed up past the house's pace before it is gone",
        )
        .max(1),
        AllowRow::new(
            "fade-snap",
            "",
            "palette/|confirm/|rename/|popup/|machines/|help/",
            "a modal's panel is solid within the first share of its pop \
             spring (`ui::motion::solid_soon`), so the terminal never reads \
             through its words; on the quicker spring that share is a frame \
             shorter",
        )
        .max(8),
        AllowRow::new(
            "jerk",
            "palette-scrim/#1/palette",
            "machines/",
            "the palette's height eases to the rows each key leaves; on the \
             quicker select spring the next key retargets it further along",
        )
        .max(1),
        AllowRow::new(
            "jerk",
            "",
            "phone/inbox-tap|phone/palette-swipe-down",
            "a phone page its control opens or closes starts from rest on \
             the quicker page spring: over a phone's height its first frames \
             speed up further past the jerk step than the house's do",
        )
        .max(6),
    ]
}
