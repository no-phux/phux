//! The plugin surfaces as the window draws them: each sidebar section a
//! quiet heading over its reserved rows, in a fixed band between the list
//! and the footer, and each widget's words in the title bar's trailing
//! group. Desktop only: the phone's sessions sheet draws neither.
//!
//! A section is the sidebar's own heading and list row, so it reads as one
//! more group of the list: no fill marks it, since the row you are looking
//! at is already the list's one filled row, and a press shows the terminal.
//! Its band keeps its height whatever its population, so a section filling
//! never moves the list, and sections are laid only while the list keeps
//! `phux_plugin::sidebar::MIN_CORE_ROWS` rows; the last declared yields
//! first. Widgets draw plain text in quiet ink: an `exec` command's SGR
//! colours are the terminal bar's, and colour here means state or identity.

use rune::El;

use crate::desk::Desk;
use crate::ui::Tokens;

/// The sections, when any plugin declares one and the window has room.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn sidebar(desk: &Desk, t: &Tokens) -> Option<El> {
    drawn::sidebar(desk, t)
}

/// The widgets that have words to show, left slot first, as one group
/// spaced apart from each other and from the window's own status.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn widgets(desk: &Desk, t: &Tokens) -> Option<El> {
    drawn::widgets(desk, t)
}

#[cfg(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos")))]
pub(super) use drawn::session_panes;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) const fn sidebar(_: &Desk, _: &Tokens) -> Option<El> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) const fn widgets(_: &Desk, _: &Tokens) -> Option<El> {
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod drawn {
    use phux_client_core::pane_label::home_path;
    use phux_plugin::sidebar::{EMPTY_WORD, MIN_CORE_ROWS, Slot, fitting, slots};
    use phux_protocol::ResourceKind;
    use phux_protocol::ids::ResourceId;
    use rune::{El, col, row, text};

    use super::super::presentation::{Pane, Row, Section, more, project};
    use crate::addressable::Addressable;
    use crate::desk::Desk;
    use crate::ui::tokens::Voice;
    use crate::ui::tokens::layout::TITLEBAR;
    use crate::ui::{ListRow, Paint, Rhythm, SidebarHeading, Tokens, return_from_sidebar};

    /// This session's terminals as the tokens read them, in the sidebar's
    /// order: tab by tab, then each terminal no tab holds as a window of
    /// its own (`rest`, the selected session's addressable terminals).
    fn panes<'a>(desk: &'a Desk, rest: &'a [Addressable]) -> Vec<Pane<'a>> {
        let tabs = &desk.connection.tabs.list;
        let tabbed = tabs.iter().enumerate().flat_map(|(index, tab)| {
            let window = desk.tab_label(tab);
            (tab.resources.iter()).map(move |id| pane(desk, id, index, window.clone()))
        });
        let alone = (rest.iter())
            .filter(|r| r.kind == ResourceKind::Terminal)
            .filter(|r| !tabs.iter().any(|tab| tab.resources.contains(&r.id)))
            .enumerate()
            .map(|(at, r)| pane(desk, &r.id, tabs.len() + at, r.label.clone()));
        tabbed.chain(alone).collect()
    }

    /// The selected session's name and its terminals as a section's tokens
    /// read them: the facts a `[ui]` script's `panes.read` reads too.
    pub(in crate::features::plugins) fn session_panes<R>(
        desk: &Desk,
        then: impl FnOnce(&str, &[Pane<'_>]) -> R,
    ) -> R {
        let session = desk.selected_session_name().unwrap_or_default();
        let rest: Vec<Addressable> = (desk.addressable().iter())
            .filter(|r| r.id.host().is_none() && r.session == session)
            .cloned()
            .collect();
        then(&session, &panes(desk, &rest))
    }

    fn pane<'a>(desk: &'a Desk, id: &'a ResourceId, index: usize, window: String) -> Pane<'a> {
        let pane = (desk.connection.topology.as_ref()).and_then(|topology| topology.pane(id));
        let activities = &desk.activities;
        Pane {
            terminal: Some(id),
            index,
            window,
            title: pane.and_then(|pane| pane.title.as_deref()),
            cwd: pane.and_then(|pane| pane.cwd.as_deref()).map(home_path),
            exit: activities.last_exit(id),
            agent: activities.agent_name(id),
            state: activities.agent_state(id),
        }
    }

    /// Where a row's words start past its inset: the list's word column,
    /// after the room an app tile and its gap take, so a section's rows
    /// read on the same edge as the terminals' names above them.
    fn word_column(t: &Tokens) -> f32 {
        t.space.s5 + Rhythm::List.metrics(t).gap
    }

    /// One reserved row's height: a list row's, so the band is the list's
    /// own pitch.
    fn slot_h(t: &Tokens) -> f32 {
        let m = Rhythm::List.metrics(t);
        m.min_h.max(m.title.line_px() + m.py + m.py)
    }

    pub(super) fn sidebar(desk: &Desk, t: &Tokens) -> Option<El> {
        let specs = &desk.plugins.surfaces.sections;
        if specs.is_empty() || desk.phone.is_some() {
            return None;
        }
        let pitch = slot_h(t) + t.list.gap;
        let body = crate::num::sat_usize(desk.window_height() / pitch);
        let fit = fitting(
            specs.iter().map(|spec| spec.rows),
            body.saturating_sub(MIN_CORE_ROWS),
        );
        if fit == 0 {
            return None;
        }
        let (session, sections) = session_panes(desk, |session, panes| {
            (session.to_owned(), project(&specs[..fit], panes))
        });
        Some(
            col()
                .key("plugin-sections")
                .w_full()
                .px(t.space.s2)
                .children(
                    sections
                        .iter()
                        .enumerate()
                        .map(|(at, section)| self::section(at, section, &session, t)),
                ),
        )
    }

    /// A heading with its count, over exactly its reserved rows.
    fn section(at: usize, section: &Section, session: &str, t: &Tokens) -> El {
        let count = section.rows.len();
        let heading = SidebarHeading::Group
            .shell(format!("plugin-section-{at}-heading"), t)
            .role("heading")
            .label(section.title.clone())
            .child(
                SidebarHeading::Group
                    .title(section.title.clone(), t)
                    .a11y_hidden(),
            )
            .children((count > 0).then(|| {
                text(count.to_string())
                    .key(format!("plugin-section-{at}-count"))
                    .font(t.ty.caption.figures())
                    .color(t.roles.text.faint.paint())
                    .a11y_hidden()
            }));
        let h = slot_h(t);
        let reserved = f32::from(section.reserved);
        let rows = slots(section.reserved, count)
            .into_iter()
            .filter_map(|slot| match slot {
                Slot::Entry(n) => Some(entry(at, n, &section.rows[n], session, t)),
                Slot::Empty => Some(quiet(EMPTY_WORD.to_owned(), h, false, t)),
                Slot::More(hidden) => Some(quiet(more(hidden), h, true, t)),
                Slot::Blank => None,
            });
        col()
            .key(format!("plugin-section-{at}"))
            .w_full()
            .role("group")
            .label(section.title.clone())
            .child(heading)
            .child(
                col()
                    .key(format!("plugin-section-{at}-rows"))
                    .role("list")
                    .focus_group()
                    .w_full()
                    .h(reserved * (h + t.list.gap) - t.list.gap)
                    .gap(t.list.gap)
                    .children(rows),
            )
    }

    /// One resolved row: the list's row, whose press shows its terminal.
    fn entry(at: usize, n: usize, row: &Row, session: &str, t: &Tokens) -> El {
        let key = format!("plugin-section-{at}-row-{n}");
        let shown = ListRow::new(key, row.text.clone(), Rhythm::List).indent(word_column(t));
        let Some(terminal) = row.terminal.clone() else {
            return shown.build(t);
        };
        let session = session.to_owned();
        shown
            .help(format!("Open {}", row.text))
            .on_press_tx(move |d: &mut Desk, tx| {
                d.show(&terminal, &session);
                return_from_sidebar(d, tx);
            })
            .build(t)
    }

    /// A row that says something about the section rather than a terminal:
    /// `none`, or how many more resolved than fit.
    fn quiet(words: String, h: f32, more: bool, t: &Tokens) -> El {
        let m = Rhythm::List.metrics(t);
        let ink = if more {
            t.roles.text.dim
        } else {
            t.roles.text.faint
        };
        row()
            .w_full()
            .h(h)
            .pl(m.pl + word_column(t))
            .items_center()
            .child(text(words).font(t.ty.caption).color(ink.paint()))
    }

    pub(super) fn widgets(desk: &Desk, t: &Tokens) -> Option<El> {
        if desk.phone.is_some() {
            return None;
        }
        let words: Vec<El> = desk
            .plugins
            .surfaces
            .widgets
            .iter()
            .filter(|widget| !widget.text.is_empty())
            .map(|widget| {
                text(widget.text.clone())
                    .key(format!("plugin-widget-{}-{}", widget.plugin, widget.id))
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint())
                    .truncate()
                    .max_w(TITLEBAR.widget_max)
                    .help(widget.plugin.clone())
            })
            .collect();
        (!words.is_empty()).then(|| {
            row()
                .key("plugin-widgets")
                .gap(t.space.s3)
                .pr(t.space.s2)
                .min_w(0.0)
                .items_center()
                .children(words)
        })
    }
}
