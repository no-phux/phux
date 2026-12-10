//! One styled line per row kind.

use crate::render::chrome::status_bar::widgets::WindowInfo;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use phux_design::State;
use phux_protocol::wire::frame::PaneUnseen;
use ratatui::style::Color;

use crate::render::chrome::{mark, state_color};
use crate::render::{clip_text, display_width};

use super::compose::justify;
use super::layout::fitting_branch;
use super::painter::SidebarPainter;
use super::projects::{foreign_member_host, roster_indent};
use super::{AgentEntry, ICON_COLUMNS, SessionRosterEntry};

impl SidebarPainter {
    /// A section header: label left, count on the shared right edge.
    pub(super) fn header_line(&self, label: &str, count: usize, text_w: u16) -> Line<'static> {
        let right = if count == 0 {
            Vec::new()
        } else {
            vec![Span::styled(
                count.to_string(),
                Style::default().fg(self.theme.dim),
            )]
        };
        justify(
            vec![Span::styled(
                clip_text(label, usize::from(text_w)),
                Style::default()
                    .fg(self.theme.sidebar_section)
                    .add_modifier(Modifier::BOLD),
            )],
            right,
            text_w,
        )
    }

    /// Render a section's empty-state placeholder: the label
    /// nested one indent under the header, dim + italic so it reads as a
    /// quiet "nothing here yet" rather than a real, selectable row.
    pub(super) fn empty_line(&self, label: &str, text_w: u16) -> Line<'static> {
        let label = clip_text(label, usize::from(text_w).saturating_sub(2));
        Line::from(Span::styled(
            format!("  {label}"),
            Style::default()
                .fg(self.theme.dim)
                .add_modifier(Modifier::ITALIC),
        ))
    }

    /// One window's row under its session: the needs-you mark when it
    /// asks, else its agent badge, else `›` when active; then the label, its
    /// unseen mark, and the branch right-aligned. The active row's bed is
    /// laid by [`Self::compose`].
    pub(super) fn name_line(&self, index: usize, w: &WindowInfo, text_w: u16) -> Line<'static> {
        let (glyph, glyph_style) = self.window_glyph(w);
        let unseen = self.unseen_suffix(w.unseen, &glyph);
        let exited = self.exit_suffix(w);
        let markers_w = [&unseen, &exited]
            .into_iter()
            .flatten()
            .map(|(marker, _)| display_width(marker))
            .sum::<usize>();
        // Reserve the unseen and retained-exit (` ×N` / ` –`) markers' cells
        // so a long label can't push them off the strip.
        let label_w = usize::from(text_w)
            .saturating_sub(4) // nested indent + glyph + space
            .saturating_sub(markers_w);
        // Two tabs with one name (both `home`) read as the same row; only
        // then does the label carry the strip's index, so unique names keep
        // their columns for the branch.
        let shared = self.windows.iter().filter(|o| o.name == w.name).count() > 1;
        let name = if shared {
            format!("{index} {}", w.name)
        } else {
            w.name.clone()
        };
        let label = clip_text(&name, label_w);
        let style = if w.active {
            Style::default()
                .fg(self.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else if w.exited.is_some() {
            Style::default().fg(self.theme.dim)
        } else {
            Style::default().fg(self.theme.text)
        };
        let mut left = vec![
            Span::raw("  "),
            Span::styled(format!("{glyph} "), glyph_style),
            Span::styled(label.clone(), style),
        ];
        for (marker, style) in [unseen, exited].into_iter().flatten() {
            left.push(Span::styled(marker, style));
        }
        let used = 4 + display_width(&label) + markers_w;
        let right =
            fitting_branch(w, usize::from(text_w).saturating_sub(used)).map_or_default(|branch| {
                vec![Span::styled(
                    branch.to_owned(),
                    Style::default().fg(self.theme.dim),
                )]
            });
        justify(left, right, text_w)
    }

    /// A retained pane's exit suffix on the ladder: ` ×N` in the
    /// failed tone for a nonzero status or a signal, ` –` in faint for a
    /// clean or unreported exit.
    fn exit_suffix(&self, w: &WindowInfo) -> Option<(String, Style)> {
        let status = w.exited.as_deref()?;
        let state = if status.is_empty() || status == "0" {
            State::Ended
        } else {
            State::Failed
        };
        let code = if state == State::Failed { status } else { "" };
        let mut style = Style::default().fg(state_color(&self.theme, state));
        if state.mark().bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        Some((format!(" {}{code}", mark(&self.theme, state)), style))
    }

    /// A pane's unseen mark (`docs/scripting.md#unseen-marks`) as a row
    /// suffix, strongest first: ` ✓` finished and ` •` bell in their tones,
    /// ` ·` output faint. `None` with no mark, or a finish the row's `glyph`
    /// already shows.
    fn unseen_suffix(&self, unseen: Option<PaneUnseen>, glyph: &str) -> Option<(String, Style)> {
        let ascii = self.theme.term.glyphs == crate::render::theme::Glyphs::Ascii;
        let (text, style) = match unseen? {
            PaneUnseen::Seen => return None,
            PaneUnseen::Finished => {
                let done = mark(&self.theme, State::Done);
                if glyph == done {
                    return None;
                }
                let mut style = Style::default().fg(state_color(&self.theme, State::Done));
                if State::Done.mark().bold {
                    style = style.add_modifier(Modifier::BOLD);
                }
                (done, style)
            }
            // A bell asks for you, as an ask does: the needs-you tone.
            PaneUnseen::Bell => {
                let bell = phux_design::tokens::STATUS
                    .iter()
                    .find(|m| m.state == "bell");
                let text = bell.map_or("!", |m| if ascii { m.ascii } else { m.glyph });
                (text, Style::default().fg(self.theme.attention))
            }
            // It printed, nothing more: a faint dot.
            PaneUnseen::Output => (
                if ascii { "." } else { "·" },
                Style::default().fg(self.theme.dim),
            ),
        };
        Some((format!(" {text}"), style))
    }

    /// A window row's glyph and its style.
    fn window_glyph(&self, w: &WindowInfo) -> (String, Style) {
        if w.attention {
            let mut style = Style::default().fg(self.theme.attention);
            if State::NeedsYou.mark().bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            return (mark(&self.theme, State::NeedsYou).to_owned(), style);
        }
        if let Some(badge) = &w.badge {
            let mut style = Style::default().fg(badge
                .style
                .fg
                .as_deref()
                .and_then(|fg| fg.parse().ok())
                .unwrap_or(self.theme.dim));
            if badge.style.bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            return (badge.glyph.clone(), style);
        }
        // Focus, not status: never a ladder mark (`●` / `*` is needs you,
        // `○` / `o` idle). In a grey theme the accent and the needs-you
        // tone are near twins, so a shared glyph left "here" and "needs
        // you" one mark apart in name only. `▸` is taken by a collapsed
        // project.
        let ascii = self.theme.term.glyphs == crate::render::theme::Glyphs::Ascii;
        let (active, inactive) = if ascii { (">", " ") } else { ("›", " ") };
        if w.active {
            (active.to_owned(), Style::default().fg(self.theme.accent))
        } else {
            (inactive.to_owned(), Style::default().fg(self.theme.dim))
        }
    }

    /// A machine segment header: the host label, with `here` flush
    /// right on the attached machine.
    pub(super) fn host_line(&self, s: &SessionRosterEntry, text_w: u16) -> Line<'static> {
        let here = s.switch_host.is_none() && !s.satellite;
        let tag = if here { "here" } else { "" };
        let label_budget = usize::from(text_w).saturating_sub(display_width(tag) + 1);
        let label = clip_text(&s.host, label_budget);
        let right = if tag.is_empty() {
            Vec::new()
        } else {
            vec![Span::styled(tag, Style::default().fg(self.theme.dim))]
        };
        justify(
            vec![Span::styled(
                label,
                Style::default()
                    .fg(self.theme.chord)
                    .add_modifier(Modifier::BOLD),
            )],
            right,
            text_w,
        )
    }

    /// One agent row: attention-ladder glyph, locator and unseen mark left,
    /// name right. An unseen `done` gets the bold check; a seen one relaxes
    /// to the idle ring; `working` gets the half ring.
    pub(super) fn agent_line(&self, e: &AgentEntry, text_w: u16) -> Line<'static> {
        // ONE badge vocabulary for the whole chrome: the same call feeds
        // a pane's own title (`render::chrome::dividers`), so a working
        // agent can never be a `◔` here and something else there.
        let badge = crate::render::chrome::agent_badge(&self.theme, e.state, e.attention, e.seen);
        let host_label = e.host.as_deref().unwrap_or("");
        let host_cols = if host_label.is_empty() {
            0
        } else {
            display_width(host_label).saturating_add(1)
        };
        let unseen = self.unseen_suffix(e.unseen, badge.glyph);
        let unseen_w = unseen
            .as_ref()
            .map_or(0, |(marker, _)| display_width(marker));
        let avail = usize::from(text_w)
            .saturating_sub(ICON_COLUMNS)
            .saturating_sub(host_cols)
            .saturating_sub(unseen_w);
        // A satellite row's locator is already the agent name (there is no
        // attachable session to name). Painting that name again as the
        // suffix would repeat it. The glyph still carries the live state.
        let name = if e.host.is_some() && e.session.as_deref() == Some(e.name.as_str()) {
            ""
        } else {
            e.name.as_str()
        };
        // A cross-session row is labelled by its SESSION, not its window: the
        // row's job is to say where in the fleet to go, and a window name
        // out of its session's context ("edit") locates nothing.
        let locator = e.session.as_ref().unwrap_or(&e.window_name);
        // The destination earns at least half the row; the name gives way.
        let loc_budget = avail.saturating_sub(display_width(name) + 1).max(avail / 2);
        let locator = clip_text(locator, loc_budget);
        let name = clip_text(
            name,
            avail
                .saturating_sub(display_width(&locator))
                .saturating_sub(1),
        );
        let mut glyph_style = Style::default().fg(badge.color);
        if badge.emphatic {
            glyph_style = glyph_style.add_modifier(Modifier::BOLD);
        }
        let mut left = vec![Span::styled(format!("{} ", badge.glyph), glyph_style)];
        if let Some(host) = &e.host {
            left.push(Span::styled(
                format!("{host} "),
                Style::default().fg(self.theme.chord),
            ));
        }
        left.push(Span::styled(locator, Style::default().fg(self.theme.text)));
        if let Some((marker, style)) = unseen {
            left.push(Span::styled(marker, style));
        }
        let right = if name.is_empty() {
            Vec::new()
        } else {
            vec![Span::styled(name, Style::default().fg(self.theme.dim))]
        };
        justify(left, right, text_w)
    }

    /// One roster line: dot, name, and a histogram of panes that need a
    /// human (`●1 ✓2`). A satellite session paints a dim dot and no counts; a
    /// quiet dot takes the session's `[[sessions]]` colour.
    pub(super) fn roster_line(&self, s: &SessionRosterEntry, text_w: u16) -> Line<'static> {
        let (dot, color) = self.roster_dot(s);
        let counts = self.roster_histogram(s);
        let counts_w: usize = counts.iter().map(|span| display_width(&span.content)).sum();
        let indent = roster_indent(s);
        let avail = usize::from(text_w).saturating_sub(2 + display_width(indent));
        // Identity keeps at least half the row even under a large histogram.
        let name_budget = avail
            .saturating_sub(counts_w + usize::from(counts_w > 0))
            .max(avail / 2);
        let name = clip_text(&s.name, name_budget);
        let style = if s.active {
            Style::default()
                .fg(self.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else if s.selectable {
            Style::default().fg(self.theme.text)
        } else {
            Style::default().fg(self.theme.dim)
        };
        let mut left = vec![
            Span::styled(indent, Style::default().fg(self.theme.dim)),
            Span::styled(format!("{dot} "), Style::default().fg(color)),
            Span::styled(name, style),
        ];
        if let Some(host) = foreign_member_host(s) {
            let used: usize = left.iter().map(|span| display_width(&span.content)).sum();
            let room = usize::from(text_w).saturating_sub(used + counts_w + 1);
            if room > 2 {
                left.push(Span::styled(
                    clip_text(&format!(" @{host}"), room),
                    Style::default().fg(self.theme.chord),
                ));
            }
        }
        justify(left, counts, text_w)
    }

    /// The counts of the rungs that need a human, each in its own glyph and
    /// colour. Working and settled panes are quiet and not counted.
    fn roster_histogram(&self, s: &SessionRosterEntry) -> Vec<Span<'static>> {
        if s.satellite {
            return Vec::new();
        }
        let rungs = [
            (
                mark(&self.theme, State::NeedsYou),
                s.blocked,
                self.theme.agent_blocked,
            ),
            (
                mark(&self.theme, State::Done),
                s.done_unvisited,
                self.theme.agent_done,
            ),
        ];
        let mut spans = Vec::new();
        for (glyph, n, color) in rungs.into_iter().filter(|(_, n, _)| *n > 0) {
            if !spans.is_empty() {
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled(
                format!("{glyph}{n}"),
                Style::default().fg(color),
            ));
        }
        spans
    }

    /// The session's dot and its colour: the attention rung while it needs
    /// you, else the `[[sessions]]` identity colour when one is configured.
    pub(super) fn roster_dot(&self, s: &SessionRosterEntry) -> (&'static str, Color) {
        let (dot, color) = self.roster_badge(s);
        let quiet = s.satellite || s.top_rank() < 3;
        let color = self
            .session_color(&s.name)
            .filter(|_| quiet)
            .map_or(color, |identity| self.theme.identity(identity));
        (dot, color)
    }

    fn roster_badge(&self, s: &SessionRosterEntry) -> (&'static str, Color) {
        let quiet = mark(&self.theme, State::Idle);
        if s.satellite {
            (quiet, self.theme.dim)
        } else {
            match s.top_rank() {
                4 => (mark(&self.theme, State::NeedsYou), self.theme.agent_blocked),
                3 => (mark(&self.theme, State::Done), self.theme.agent_done),
                // Working is quiet: the dot only lights for what needs you.
                1 | 2 => (quiet, self.theme.agent_idle),
                _ => (quiet, self.theme.dim),
            }
        }
    }

    /// Render the `+N more` overflow row: dim and indented
    /// like an empty state, because it is chrome rather than a target you
    /// aim at — though clicking it does open the fleet dashboard.
    pub(super) fn overflow_line(&self, hidden: usize, text_w: u16) -> Line<'static> {
        let label = clip_text(
            &format!("+{hidden} more"),
            usize::from(text_w).saturating_sub(2),
        );
        Line::from(Span::styled(
            format!("  {label}"),
            Style::default().fg(self.theme.dim),
        ))
    }

    /// A footer affordance row: the action glyph in the section register,
    /// the word in `dim`.
    pub(super) fn affordance_line(&self, label: &str, text_w: u16) -> Line<'static> {
        let label = clip_text(label, usize::from(text_w));
        Line::from(self.affordance_spans(&label))
    }

    fn affordance_spans(&self, label: &str) -> Vec<Span<'static>> {
        let mut chars = label.chars();
        let glyph = chars.next().map_or_default(String::from);
        let rest = chars.as_str().to_owned();
        vec![
            Span::styled(glyph, Style::default().fg(self.theme.chord)),
            Span::styled(rest, Style::default().fg(self.theme.dim)),
        ]
    }
}
