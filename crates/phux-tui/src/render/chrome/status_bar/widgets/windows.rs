//! `windows` widget — the tmux-style tab bar.

use std::collections::BTreeMap;

use phux_config::widget::kinds::windows::{WindowsOpts, parse};

use super::{
    Cell, CellHit, CellStyle, StatusWidget, WidgetCells, WidgetContext, WidgetError, WindowInfo,
    display_width,
};

/// `windows` (tab-bar) widget.
#[derive(Debug, Clone)]
pub struct WindowsWidget {
    /// Style applied to the active window's segment.
    pub active: CellStyle,
    /// Style applied to inactive windows' segments.
    pub inactive: CellStyle,
    /// Ink layered over the segment style for the `{index}` part.
    pub index: CellStyle,
    /// Literal text placed between segments.
    pub separator: String,
    /// Per-segment template; `{index}` and `{name}` are substituted.
    pub format: String,
}

impl WindowsWidget {
    /// The cells of window `i`'s tab, markers and hit stamps included.
    /// `format` is walked part by part so `{index}` and the badge can take
    /// their own ink on the segment's background. `unseen` draws the tab's
    /// unseen mark, the first thing a crowded bar drops.
    fn segment(&self, i: usize, w: &WindowInfo, unseen: bool) -> Vec<Cell> {
        let base = if w.active {
            self.active.clone()
        } else {
            self.inactive.clone()
        };
        let index_style = base.layered(&self.index);
        let mut segment = Vec::new();
        let mut rest = self.format.as_str();
        while !rest.is_empty() {
            let next = [rest.find("{index}"), rest.find("{name}")]
                .into_iter()
                .flatten()
                .min();
            let Some(at) = next else {
                push_text(&mut segment, rest, &base);
                break;
            };
            push_text(&mut segment, &rest[..at], &base);
            rest = &rest[at..];
            if let Some(after) = rest.strip_prefix("{index}") {
                push_text(&mut segment, &i.to_string(), &index_style);
                rest = after;
            } else if let Some(after) = rest.strip_prefix("{name}") {
                push_name(&mut segment, w, &base, unseen);
                rest = after;
            }
        }
        // Every segment cell selects window `i`; separators stay inert.
        for cell in &mut segment {
            cell.hit = Some(CellHit::Window(i));
        }
        segment
    }
}

/// The `{name}` part of a tab: badge, label, then the state markers, with
/// the unseen mark before the exit one as the sidebar orders them.
fn push_name(segment: &mut Vec<Cell>, w: &WindowInfo, base: &CellStyle, unseen: bool) {
    if let Some(badge) = &w.badge {
        push_text(segment, &badge.glyph, &base.layered(&badge.style));
        push_text(segment, " ", base);
    }
    let mut text = w.name.clone();
    if w.zoomed {
        text.push_str(" Z");
    }
    if let Some(marker) = w.needs_you_marker() {
        text.push_str(&marker);
    }
    push_text(segment, &text, base);
    let shown = w.badge.as_ref().map_or("", |badge| badge.glyph.as_str());
    let mark = w
        .unseen
        .filter(|_| unseen)
        .and_then(|mark| crate::render::chrome::unseen_mark(w.glyphs, mark, shown));
    if let Some((glyph, slot, bold)) = mark {
        let style = CellStyle {
            fg: Some(format!("theme.{slot}")),
            bold,
            ..CellStyle::default()
        };
        push_text(segment, " ", base);
        push_text(segment, glyph, &base.layered(&style));
    }
    if let Some(marker) = w.exited_marker() {
        push_text(segment, &marker, base);
    }
}

/// Append `text` to `cells` in `style`.
fn push_text(cells: &mut Vec<Cell>, text: &str, style: &CellStyle) {
    if text.is_empty() {
        return;
    }
    let style = (!style.is_plain()).then(|| style.clone());
    cells.extend(WidgetCells::from_styled(text, style).cells);
}

impl WindowsWidget {
    fn separator_cells(&self) -> Vec<Cell> {
        WidgetCells::from_text(&self.separator).cells
    }

    /// A one-cell navigation target for the nearest hidden tab.
    fn overflow_mark(&self, glyph: char, target: usize) -> Vec<Cell> {
        let mut cells = Vec::new();
        push_text(&mut cells, &glyph.to_string(), &self.inactive);
        for cell in &mut cells {
            cell.hit = Some(CellHit::Window(target));
        }
        cells
    }

    /// Cells of the strip showing tabs `lo..=hi`, separators and overflow
    /// marks included. Measured in columns, like `separator_cells`: a
    /// separator can be double-width.
    fn windowed_width(&self, seg_widths: &[usize], lo: usize, hi: usize) -> usize {
        let sep = display_width(&self.separator);
        let tabs: usize = seg_widths[lo..=hi].iter().sum();
        let seps = sep.saturating_mul(hi - lo);
        let marks = usize::from(lo > 0) + usize::from(hi + 1 < seg_widths.len());
        tabs + seps + marks
    }

    /// Grow around the active tab, preferring the next tab on ties.
    fn visible_range(&self, widths: &[usize], active: usize, budget: usize) -> (usize, usize) {
        let (mut lo, mut hi) = (active, active);
        loop {
            let grew_hi =
                hi + 1 < widths.len() && self.windowed_width(widths, lo, hi + 1) <= budget;
            if grew_hi {
                hi += 1;
            }
            let grew_lo = lo > 0 && self.windowed_width(widths, lo - 1, hi) <= budget;
            if grew_lo {
                lo -= 1;
            }
            if !grew_hi && !grew_lo {
                return (lo, hi);
            }
        }
    }

    /// Consume the measured segments, adding navigation at the visible edges.
    fn render_range(&self, segments: Vec<Vec<Cell>>, lo: usize, hi: usize) -> WidgetCells {
        let total = segments.len();
        let sep = self.separator_cells();
        let mut cells = Vec::new();
        if lo > 0 {
            cells.extend(self.overflow_mark('\u{2039}', lo - 1));
        }
        for (n, segment) in segments.into_iter().skip(lo).take(hi - lo + 1).enumerate() {
            if n > 0 {
                cells.extend(sep.iter().cloned());
            }
            cells.extend(segment);
        }
        if hi + 1 < total {
            cells.extend(self.overflow_mark('\u{203a}', hi + 1));
        }
        WidgetCells { cells }
    }

    /// Keep navigation beside a clipped active label whenever there is room
    /// for at least its index and ellipsis. Tiny grids prioritize the label.
    fn clipped_anchor(
        &self,
        mut segments: Vec<Vec<Cell>>,
        active: usize,
        budget: usize,
    ) -> WidgetCells {
        let marks = usize::from(active > 0) + usize::from(active + 1 < segments.len());
        let navigable = budget >= marks + 2;
        let mut anchor = WidgetCells {
            cells: std::mem::take(&mut segments[active]),
        };
        anchor.clip(budget - if navigable { marks } else { 0 });
        if !navigable {
            return anchor;
        }
        segments[active] = anchor.cells;
        self.render_range(segments, active, active)
    }
}

impl StatusWidget for WindowsWidget {
    fn render(&self, ctx: &WidgetContext<'_>) -> WidgetCells {
        let sep = self.separator_cells();
        let mut cells: Vec<Cell> = Vec::new();
        for (i, w) in ctx.windows.iter().enumerate() {
            if i > 0 {
                cells.extend(sep.iter().cloned());
            }
            cells.extend(self.segment(i, w, true));
        }
        WidgetCells { cells }
    }

    /// Drop the unseen marks first, then whole tabs, never parts of one
    /// (`0:alpha 1:` would read as a window named `1:`): show the active
    /// tab, then its neighbours outward while they fit, with `‹` / `›`
    /// standing in for the hidden ones. Below the active tab's own width its
    /// label clips, keeping the index.
    fn render_within(&self, ctx: &WidgetContext<'_>, budget: usize) -> WidgetCells {
        if budget == 0 || ctx.windows.is_empty() {
            return WidgetCells { cells: Vec::new() };
        }

        let measure = |unseen: bool| {
            let tabs = ctx.windows.iter().enumerate();
            let segments: Vec<Vec<Cell>> = tabs.map(|(i, w)| self.segment(i, w, unseen)).collect();
            let widths: Vec<usize> = segments.iter().map(Vec::len).collect();
            (segments, widths)
        };
        let last = ctx.windows.len() - 1;
        let (mut segments, mut widths) = measure(true);
        if self.windowed_width(&widths, 0, last) > budget {
            (segments, widths) = measure(false);
        }

        if self.windowed_width(&widths, 0, last) <= budget {
            return self.render_range(segments, 0, last);
        }

        let active = ctx.windows.iter().position(|w| w.active).unwrap_or(0);

        if self.windowed_width(&widths, active, active) > budget {
            return self.clipped_anchor(segments, active, budget);
        }

        let (lo, hi) = self.visible_range(&widths, active, budget);
        let result = self.render_range(segments, lo, hi);
        debug_assert!(result.len() <= budget, "windows widget overran its budget");
        result
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    let WindowsOpts {
        active,
        inactive,
        index,
        separator,
        format,
    } = parse(opts)?;
    Ok(Box::new(WindowsWidget {
        active,
        inactive,
        index,
        separator,
        format,
    }))
}
