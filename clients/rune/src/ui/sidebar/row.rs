//! A sidebar row: one tab with inline members, or a resource no tab holds.

use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Color, El, Key, col, el, row, text};

use super::super::rows::{Base, State as Forced, forced_face};
use super::super::{Paint, Tokens, tile};
use super::{drag, face, return_from_sidebar};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::Desk;
use crate::host_color;
use crate::ui::tokens::Voice;

/// A row: one tab of its session, or a resource no tab holds, with its session
/// kept separately actionable. It reads as the work it
/// holds: who does it (the tile), how it goes (the tile's badge) and what
/// it is (the task, else the program and its folder).
#[derive(Hash)]
pub(super) struct Row<'a> {
    /// The row's lead resource, which names it and keys it.
    pub(super) id: &'a ResourceId,
    /// What a press shows: the pane the tab last had the keyboard in.
    pub(super) target: &'a ResourceId,
    pub(super) session: &'a str,
    pub(super) name: String,
    pub(super) place: Option<String>,
    pub(super) key: Option<SessionKey>,
    pub(super) agent: Option<&'a str>,
    pub(super) identity: Identity,
    /// The loudest of its panes' marks.
    pub(super) mark: Mark,
    /// How many panes the tab splits into.
    pub(super) panes: usize,
    pub(super) selected: bool,
    /// Actual tab members, for the inline controls. Empty for singles.
    pub(super) members: Vec<Member>,
    /// The terminal's machine and its colour, so a recolour redraws.
    pub(super) host: (&'a str, u32),
    /// The session's colour, for its quiet mark.
    pub(super) color: Option<u32>,
    /// A look forced for the gallery's states page; `Rest` is the live row.
    pub(super) state: Forced,
}

#[derive(Hash)]
pub(super) struct Member {
    pub(super) id: ResourceId,
    pub(super) name: String,
    pub(super) caption: String,
    pub(super) selected: bool,
    pub(super) mark: Mark,
}

impl Row<'_> {
    /// The existing identity tile, with its spoken state kept beside the row.
    fn identity(&self, ground: Color, t: &Tokens) -> El {
        let lead = tile::tile(&self.identity, self.mark, self.panes, ground, t);
        match (self.mark != Mark::None)
            .then(|| face(self.mark, t).word)
            .flatten()
        {
            Some(word) => el().child(lead).label(word),
            None => lead,
        }
    }

    /// Useful detail remains readable at rest; disabled text stays quiet.
    fn inks(&self, t: &Tokens) -> (Color, Color) {
        let quiet = if self.state == Forced::Disabled {
            t.roles.text.faint
        } else {
            t.roles.text.dim
        };
        let name = if self.state == Forced::Disabled {
            t.roles.text.faint
        } else {
            t.roles.text.text
        };
        (quiet.paint(), name.paint())
    }

    /// What a screen reader and the tooltip add to the name: the agent and
    /// its status word, where it is, and how many panes it holds, so two
    /// rows with one name always read differently. Whether the word leads.
    pub(super) fn detail(&self, t: &Tokens) -> Option<(String, bool)> {
        let word = (self.mark != Mark::None)
            .then(|| face(self.mark, t).word)
            .flatten();
        let doing = match (self.agent, word) {
            (Some(agent), Some(word)) => Some((format!("{agent} · {word}"), true)),
            (None, Some(word)) => Some((word.to_owned(), true)),
            (Some(agent), None) => Some((agent.to_owned(), false)),
            (None, None) => None,
        };
        let split = (self.panes > 1).then(|| {
            format!(
                "{} panes: {}",
                self.panes,
                self.members
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        });
        let (mut words, tinted) = doing.unwrap_or_default();
        for part in [self.place.clone(), split].into_iter().flatten() {
            if !words.is_empty() {
                words.push_str(" · ");
            }
            words.push_str(&part);
        }
        (!words.is_empty()).then_some((words, tinted))
    }

    /// Attention earns a word on the context line. The leading glyph
    /// already shows routine states, and every state is named in the row.
    fn attention(&self, disabled: bool, t: &Tokens) -> Option<El> {
        if disabled || !self.mark.needs_you() || self.mark == Mark::Done {
            return None;
        }
        let f = face(self.mark, t);
        f.word.map(|word| {
            text(word)
                .font(t.ty.caption.medium())
                .color(f.ink)
                .a11y_hidden()
        })
    }

    fn place(&self, quiet: Color, t: &Tokens) -> Option<El> {
        self.place.as_ref().map(|place| {
            text(place.clone())
                .font(t.ty.caption)
                .color(quiet)
                .truncate_middle()
                .min_w(0.0)
                .a11y_hidden()
        })
    }

    fn context(&self, quiet: Color, disabled: bool, t: &Tokens) -> Option<El> {
        self.attention(disabled, t).or_else(|| self.place(quiet, t))
    }

    /// Keep the title's full width and let location elide before the status or count.
    fn split_context(&self, quiet: Color, disabled: bool, t: &Tokens) -> El {
        let count = text(self.panes.to_string())
            .font(t.ty.caption.figures())
            .color(quiet)
            .min_w(t.space.s4)
            .align(rune::Align::End)
            .a11y_hidden();
        row()
            .w_full()
            .min_w(0.0)
            .mt(t.space.s0_5)
            .gap(t.space.s2)
            .items_center()
            .children(self.attention(disabled, t))
            .child(self.place(quiet, t).unwrap_or_else(el).grow(1.0))
            .child(count)
    }
}

/// Real split members are directly selectable, not a hidden disclosure. The
/// row owns keyboard focus; Left/Right reach members without another Tab stop.
fn member(member: &Member, session: &str, disabled: bool, t: &Tokens) -> El {
    let (id, session) = (member.id.clone(), session.to_owned());
    let word = member.mark.word();
    let label = if word.is_empty() {
        member.name.clone()
    } else {
        format!("{} · {word}", member.name)
    };
    let ink = match (disabled, member.selected) {
        (true, _) => t.roles.text.faint,
        (false, true) => t.roles.text.text,
        (false, false) => t.roles.text.dim,
    };
    let base = super::super::pressable(format!("sidebar-member-{}", member.id), t)
        .min_w(t.space.pointer_min)
        .min_h(t.space.pointer_min)
        .max_w(t.space.s16 + t.space.s2)
        .px(t.space.s0_5)
        .items_center()
        .radius(t.radius.sm)
        .focusable(false)
        .label(label)
        .help(format!("Open {}", member.name))
        .child(
            text(member.caption.clone())
                // Selection changes ink and puts down an underline, so it
                // cannot move a neighbour onto another line.
                .font(t.ty.caption)
                .color(ink.paint())
                // A duplicate caption ends with the pane id.
                .truncate_middle(),
        );
    // Forced colours can give current and neighbouring captions identical ink.
    // Mark the actual shown member without changing its pitch or hit bounds.
    let base = if member.selected {
        base.description_static("Current pane").child(
            el().key("sidebar-current-member")
                .pin(
                    Some(t.space.s0_5),
                    None,
                    Some(t.space.s0_5),
                    Some(t.space.s0_5),
                )
                .h(t.space.hairline)
                .fill(ink.paint())
                .inert()
                .a11y_hidden(),
        )
    } else {
        base
    };
    if disabled {
        base.inert()
    } else {
        base.on_press_tx(move |d: &mut Desk, tx| {
            d.show(id.clone(), &session);
            return_from_sidebar(d, tx);
        })
    }
}

fn name(
    pane: &Row,
    ink: Color,
    quiet: Color,
    disabled: bool,
    session: Option<&super::Header>,
    t: &Tokens,
) -> El {
    let title_font = t.ty.body.lh(t.ty.label.line_px());
    let title = text(pane.name.clone())
        .key("sidebar-resource-title")
        .font(if pane.selected {
            title_font.medium()
        } else {
            title_font
        })
        .color(ink)
        .truncate()
        .w_full()
        .min_w(0.0)
        .a11y_hidden();
    let base = col().grow(1.0).min_w(0.0).child(title);
    if let Some(session) = session {
        return base.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(t.space.s1)
                .items_center()
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(t.space.s1)
                        .items_center()
                        .child(
                            super::session_heading(session, true, t)
                                .shrink()
                                .min_w(t.space.pointer_min)
                                .h(t.space.pointer_min),
                        )
                        .children(pane.context(quiet, disabled, t).map(|words| {
                            words.max_w(t.space.s16 + t.space.s2).truncate()
                        })),
                )
                // Closing belongs to the session line, not a blank column
                // beside the resource title. Its target and hover group stay.
                .children(session.key.map(|key| {
                    super::super::reveal(
                        super::actions::session_controls(Some(key), session.name, t),
                        true,
                    )
                })),
        );
    }
    if pane.members.is_empty() {
        return base.children(pane.context(quiet, disabled, t));
    }
    // Keep the declared order (also the Left/Right order). Wrap whole
    // targets before long captions can squeeze a neighbour out of the row.
    let members = row()
        .w_full()
        .min_w(0.0)
        .gaps(t.space.s0_5, t.space.s1)
        .items_center()
        .flex_wrap()
        .children(
            pane.members
                .iter()
                .map(|item| member(item, pane.session, disabled, t)),
        );
    base.child(members)
        .child(pane.split_context(quiet, disabled, t))
}

pub(super) fn pane_row(pane: &Row, t: &Tokens) -> El {
    render_row(pane, None, t)
}

/// One flat resource row, with a separately owned session handle in its quiet
/// context line. The whole row still accepts drops on the session.
pub(super) fn single_row(pane: &Row, session: &super::Header, t: &Tokens) -> El {
    let body = el()
        .key(format!("session-{}", session.id))
        .w_full()
        .child(render_row(pane, Some(session), t));
    drag::reorderable(body, session.key, session.target, t)
}

fn render_row(pane: &Row, session: Option<&super::Header>, t: &Tokens) -> El {
    let selected = pane.selected;
    let sidebar = t.roles.layer.sidebar.paint();
    let host = host_color::on(pane.host.0, sidebar);
    let state = pane.state;
    let disabled = state == Forced::Disabled;
    let (quiet, name_ink) = pane.inks(t);
    let said = pane.detail(t).map(|(words, _)| words).unwrap_or_default();
    let tip = if said.is_empty() {
        pane.name.clone()
    } else {
        format!("{}: {said}", pane.name)
    };
    let under = if selected {
        Base::Selected
    } else {
        Base::Plain
    };
    let base = forced_face(row().key(format!("pane-{}", pane.id)), under, state, t);
    let base = if state == Forced::Rest {
        t.kit.interactive(base)
    } else {
        base
    };
    let row = base
        .w_full()
        .min_h(t.space.s8)
        .py(t.space.s0_5)
        .pl(t.space.s1)
        .pr(t.space.s2)
        .gap(t.space.s2)
        .radius(t.radius.sm)
        .items_center()
        .hover_group()
        .focusable(!disabled)
        .focus_selected(selected)
        .cursor(rune::Cursor::Pointer)
        .label(format!("{} in session {}", pane.name, pane.session))
        .description(said)
        .help(tip)
        .child(pane.identity(sidebar, t).self_start().mt(t.space.s0_5))
        .child(name(pane, name_ink, quiet, disabled, session, t))
        .children(selected.then(|| host_color::stripe(host, t)));
    // An outward ring can be clipped by the scroll viewport or visually
    // merge with a selection rail. In forced colours keep it inside.
    let row = if t.forced {
        let width = t.space.focus_ring.width;
        row.focus_ring(width, -width, t.roles.border.focus.paint())
    } else {
        row
    };
    row_actions(row, pane)
}

/// Keep pointer selection, remembered split targets and drag ownership.
fn row_actions(row: El, pane: &Row) -> El {
    if pane.state == Forced::Disabled {
        return row;
    }
    let (target, session) = (pane.target.clone(), pane.session.to_owned());
    let row = row.on_press_tx(move |d: &mut Desk, tx| {
        d.show(target.clone(), &session);
        return_from_sidebar(d, tx);
    });
    let members: Vec<_> = pane
        .members
        .iter()
        .map(|m| (m.id.clone(), m.selected))
        .collect();
    let session = pane.session.to_owned();
    let row = row.on_key(move |d: &mut Desk, event, _| {
        let next = match event.key {
            Key::Left => false,
            Key::Right => true,
            _ => return false,
        };
        if members.is_empty() {
            return true;
        }
        let at = members
            .iter()
            .position(|(_, selected)| *selected)
            .unwrap_or(0);
        let index = if next {
            (at + 1) % members.len()
        } else {
            (at + members.len() - 1) % members.len()
        };
        d.show(members[index].0.clone(), &session);
        true
    });
    // A split moves as its tab, from the tab strip; a lone pane drags here.
    match pane.key {
        Some(key) if pane.panes == 1 => drag::resource(row, pane.id, key),
        Some(key) => drag::resource_target(row, pane.id, key),
        None => row,
    }
}
