//! A second view belongs inside its terminal's stable row. Discovery must
//! neither rename the terminal nor give its press to the conversation.
use super::*;
use crate::addressable::{Addressable, Agent};
use crate::ui::Pressable;

#[derive(Hash)]
pub(in crate::ui::sidebar) struct Conversation<'a> {
    id: &'a ResourceId,
    title: &'a str,
    agent: &'a Agent,
    identity: Identity,
    pub(super) selected: bool,
}

impl<'a> Conversation<'a> {
    pub(super) fn new(desk: &Desk, child: &'a Addressable) -> Option<Self> {
        Some(Self {
            id: &child.id,
            title: &child.label,
            agent: child.agent.as_ref()?,
            identity: child.presentation(desk).identity,
            selected: desk.selection_target() == Some(&child.id),
        })
    }

    pub(super) fn action(&self, pane: &Row<'_>, merged: bool, t: &Tokens) -> El {
        let id = self.id.clone();
        let agent = self.agent.clone();
        let label = format!("OpenCode · {}", self.title);
        let s = &t.space;
        // The center of the terminal must still activate the terminal. Keep
        // the attention word ahead of the title, which can safely elide.
        let attention = (!merged).then(|| pane.attention(t)).flatten();
        let width = (f32::from(pane.room) / 2.0 - s.s6).max(s.pointer_min);
        let mark = (!same_mark(&self.identity, &pane.identity)).then(|| {
            tile::mark(
                &self.identity,
                Mark::None,
                t.roles.layer.sidebar.paint(),
                t.icon.size.sm,
                t,
            )
        });
        let action = row()
            .key(element_keys::sidebar_row(&id))
            .min_w(s.pointer_min)
            .max_w(width)
            .shrink()
            .min_h(s.pointer_min)
            .px(s.s1)
            .gap(s.s1)
            .radius(t.nested(t.radius.md, s.s1))
            .items_center()
            .label(label.clone())
            .help(label)
            .role("button")
            .focusable(true)
            .focus_selected(self.selected)
            .children(mark)
            .child(
                text(self.title.to_owned())
                    .font(t.ty.caption.medium())
                    .color(t.roles.text.text.paint())
                    .min_w(0.0)
                    .shrink()
                    .truncate()
                    .a11y_hidden(),
            )
            .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
                if let Some(target) = d.addressable_of(&id)
                    && target.agent.as_ref() == Some(&agent)
                {
                    let tab = d.shown_tab();
                    d.show(&id, &target.session);
                    d.land_tab_change(tab, tx);
                    return_from_sidebar(d, tx);
                }
            });
        let action = action.pressable(t);
        let action = if self.selected {
            crate::ui::lifted(action, t)
        } else {
            action
        };
        row()
            .grow(1.0)
            .min_w(s.pointer_min)
            .justify_end()
            .items_center()
            .gap(s.s1)
            .children(attention)
            .child(action)
    }
}

/// Whether two identities draw the same glyph, so a paired action beside
/// a row does not repeat the icon its lead tile already shows.
fn same_mark(a: &Identity, b: &Identity) -> bool {
    if a.glyph.is_some() || b.glyph.is_some() {
        return a.glyph == b.glyph;
    }
    match (&a.tool, &b.tool) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a.kind == b.kind && a.agent == b.agent,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceKind;

    use super::*;

    fn with_tool(kind: ResourceKind, tool: &str) -> Identity {
        Identity {
            kind,
            tool: Some(tool.to_owned()),
            agent: true,
            glyph: None,
        }
    }

    fn plain(kind: ResourceKind) -> Identity {
        Identity {
            kind,
            tool: None,
            agent: false,
            glyph: None,
        }
    }

    #[test]
    fn paired_action_omits_only_a_duplicate_lead_mark() {
        let led = with_tool(ResourceKind::Terminal, "opencode");
        let paired = with_tool(ResourceKind::AgentSession, "opencode");
        assert!(same_mark(&led, &paired));
        assert!(!same_mark(
            &with_tool(ResourceKind::Terminal, "claude"),
            &paired
        ));
        let glyph = Identity {
            kind: ResourceKind::Terminal,
            tool: None,
            agent: false,
            glyph: Some(">_".to_owned()),
        };
        assert!(same_mark(&glyph, &glyph));
        assert!(!same_mark(
            &plain(ResourceKind::Terminal),
            &plain(ResourceKind::AgentSession)
        ));
    }
}
