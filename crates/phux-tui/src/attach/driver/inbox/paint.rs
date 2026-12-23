use super::{Action, Decision, Inbox, Mode, Payload, TABS, allows, primary, tab};
use crate::render::{Theme, clip_left, clip_text};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};

fn clean(s: &str) -> String {
    clip_text(s, usize::MAX)
}

fn card(item: &Decision, mode: &Mode) -> Vec<String> {
    let mut lines = match &item.payload {
        Payload::Approval { approval_id } => vec![format!("Approval  {approval_id}")],
        Payload::FreeText { prompt } => prompt.lines().map(str::to_owned).collect(),
        Payload::Diff { artifact } => std::iter::once("Diff".to_owned())
            .chain(artifact.lines().map(str::to_owned))
            .collect(),
        Payload::Preview { before, after } => format!("Before  {before}\nAfter   {after}")
            .lines()
            .map(str::to_owned)
            .collect(),
        Payload::Table { columns, rows } => std::iter::once(columns)
            .chain(rows)
            .map(|cells| cells.join(" | "))
            .collect(),
        Payload::Choice { choices } => choices
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let mark = if matches!(mode, Mode::Choose(at) if *at == i) {
                    ">"
                } else {
                    " "
                };
                format!("{mark} {label}")
            })
            .collect(),
    };
    lines.extend(item.artifacts.iter().map(|s| format!("File  {s}")));
    if let Some(value) = &item.value {
        lines.push(format!("Reply  {value}"));
    }
    lines
}

fn actions(row: &Decision) -> String {
    let mut keys = Vec::new();
    if let Some((_, name)) = primary(row) {
        keys.push(format!("a {name}"));
    }
    for (action, hint) in [
        (Action::Choose, "Enter Choose"),
        (Action::Answer, "Enter Answer"),
        (Action::Steer, "Space Steer"),
        (Action::Deny, "n Deny"),
        (Action::Resolve, "r Resolve"),
        (Action::Defer, "d Defer"),
        (Action::Undo, "z Undo"),
    ] {
        if allows(row, action) {
            keys.push(hint.into());
        }
    }
    keys.join("  ")
}

fn badge(item: &Decision) -> String {
    let agent = item
        .provenance
        .harness
        .as_deref()
        .unwrap_or(&item.provenance.host);
    format!("[{}] [{}]", clean(agent), clean(&item.source))
}

impl Inbox {
    pub(super) fn paint(&self, area: Rect, theme: &Theme) -> Buffer {
        let mut buf = Buffer::empty(area);
        let body = Style::new().fg(theme.text).bg(theme.surface);
        buf.set_style(area, body);
        if !super::readable(area) {
            Paragraph::new("Enlarge terminal").render(area, &mut buf);
            return buf;
        }
        let tabs = TABS.iter().enumerate().map(|(i, name)| {
            let n = self.items.iter().filter(|row| tab(row) == i).count();
            let style = if self.tab == i {
                body.fg(theme.accent).add_modifier(Modifier::BOLD)
            } else {
                body.fg(theme.dim)
            };
            Span::styled(format!("{name} {n}   "), style)
        });
        buf.set_line(0, 0, &Line::from_iter(tabs), area.width);
        let footer = area.height - 2;
        let rows = if matches!(self.mode, Mode::Detail) {
            0
        } else {
            (area.height / 3).min(9)
        };
        let detail = Rect::new(0, rows + 1, area.width, footer - rows - 1);
        if let Some(item) = self.selected() {
            if rows > 0 {
                self.list(&mut buf, rows, theme);
            }
            self.detail(&mut buf, detail, item, theme);
        } else {
            let message = match (self.filter.is_empty(), self.tab) {
                (false, _) => "No matches. / then Enter clears the filter.",
                (true, 0) if self.live_error.is_some() => "Live decisions unavailable",
                (true, 0) => "Inbox Zero",
                _ => "Nothing here",
            };
            buf.set_stringn(0, 2, message, area.width.into(), body.fg(theme.accent));
        }
        let hint = self.hint(usize::from(area.width));
        buf.set_stringn(
            0,
            footer,
            clean(&hint),
            area.width.into(),
            body.fg(theme.accent),
        );
        let status = if !self.notice.is_empty() {
            self.notice.clone()
        } else if let Some(error) = &self.live_error {
            format!("Partial list: {error}")
        } else {
            format!(
                "Tab view  j/k move  / filter {}  PgUp/Dn read  p pane  Ctrl-] back  q quit",
                self.filter
            )
        };
        buf.set_stringn(
            0,
            footer + 1,
            clean(&status),
            area.width.into(),
            body.fg(theme.dim),
        );
        buf
    }

    fn list(&self, buf: &mut Buffer, rows: u16, theme: &Theme) {
        let start = self.at.saturating_sub(usize::from(rows) - 1);
        let width = usize::from(buf.area.width);
        for y in 0..rows {
            let i = start + usize::from(y);
            let Some(&index) = self.visible.get(i) else {
                break;
            };
            let item = &self.items[index];
            let bars = "|".repeat(1 + usize::from(item.urgency) / 64);
            let (mark, style) = if i == self.at {
                (">", theme.on_selection(Style::new().fg(theme.selection_fg)))
            } else {
                (" ", Style::new().fg(theme.text))
            };
            let badges = clip_text(&badge(item), width / 3);
            let line = format!(
                "{mark} {bars:4} {:3} {badges}  {}",
                item.urgency, item.title
            );
            buf.set_string(0, y + 1, clip_text(&line, width), style);
        }
    }

    fn detail(&self, buf: &mut Buffer, area: Rect, row: &Decision, theme: &Theme) {
        let title = format!(
            "{}  r{}  {}  {}",
            row.title,
            row.revision,
            badge(row),
            row.provenance.pane.as_deref().unwrap_or_default()
        );
        let mut lines = vec![Line::styled(
            clean(&title),
            Style::new().fg(theme.title).add_modifier(Modifier::BOLD),
        )];
        lines.extend(card(row, &self.mode).iter().map(|s| Line::raw(clean(s))));
        let wrap = Wrap { trim: false };
        let scroll = match self.mode {
            // Count visual rows, including a wrapped title and earlier choices.
            Mode::Choose(i) => {
                Paragraph::new(lines.iter().take(i + 1).cloned().collect::<Vec<_>>())
                    .wrap(wrap)
                    .line_count(area.width)
            }
            _ => usize::from(self.scroll),
        };
        let paragraph = Paragraph::new(lines).wrap(wrap);
        let max = paragraph
            .line_count(area.width)
            .saturating_sub(area.height.into());
        paragraph
            .scroll((u16::try_from(scroll.min(max)).unwrap_or(u16::MAX), 0))
            .render(area, buf);
    }

    fn hint(&self, width: usize) -> String {
        let (label, edit) = match &self.mode {
            Mode::Filter(edit) => ("Filter", edit),
            Mode::Write(Action::Steer, edit) => ("Steer", edit),
            Mode::Write(_, edit) => ("Answer", edit),
            Mode::Choose(_) => return "j/k select  Enter choose  Esc cancel".into(),
            Mode::Stale => return "Decision changed. Esc to review.".into(),
            Mode::Browse | Mode::Detail => {
                let mut keys = self.selected().map_or_default(actions);
                if matches!(self.mode, Mode::Detail) {
                    keys.insert_str(0, "Esc list  ");
                }
                if self.undo.is_some() && !keys.contains("z Undo") {
                    keys.push_str("  z Undo last");
                }
                return keys;
            }
        };
        let (left, right) = edit.split_at_cursor();
        let tail = clip_left(left, width.saturating_sub(label.len() + 4));
        format!("{label}: {tail}|{right}")
    }
}
