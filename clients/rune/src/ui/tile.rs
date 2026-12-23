//! Shared navigation identity: declared program glyph, declared tool mark, then
//! resource kind. Singles are flat; only actual multi-member tabs have edges.
use phux_design::State;
use phux_protocol::ids::ResourceKind;
use rune::{Color, El, Icon, el, text};

use super::state_marks::{face, state_of, tells};
use super::tokens::identity::{TileKind, tile_face};
use super::{Paint, Tokens, icons};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::ui::tokens::Voice;

#[path = "identity_marks.rs"]
mod marks;

/// The view a pane switches to from its terminal.
#[derive(Clone, Copy)]
pub(crate) enum PaneMode {
    /// OpenCode's own conversation.
    #[cfg_attr(
        not(feature = "opencode-view"),
        expect(dead_code, reason = "only OpenCode's switch picks it")
    )]
    OpenCode,
    /// An agent's transcript, read as a chat.
    Chat,
}

impl PaneMode {
    const fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::Chat => "Chat",
        }
    }

    fn mark(self) -> &'static Icon {
        match self {
            Self::OpenCode => &marks::OPENCODE,
            Self::Chat => &icons::CHAT,
        }
    }
}

/// The same two marks as the inventory, in a stable order in either mode.
pub(crate) fn pane_mode(
    native: bool,
    mode: PaneMode,
    desk: &crate::desk::Desk,
    in_pane_header: bool,
    action: El,
    suffix: &str,
    t: &Tokens,
) -> El {
    let phone = desk.phone.is_some();
    let mode_name = |agent: bool| if agent { mode.name() } else { "Terminal" };
    let selected = mode_name(native);
    let compact = phone || in_pane_header || desk.compact_toolbar();
    let segment = |e: El, agent: bool| {
        let active = native == agent;
        let ink = if active {
            t.roles.text.text
        } else {
            t.roles.text.dim
        };
        let control = e.center().radius(t.radius.md).min_h(t.space.pointer_min);
        let control = if compact {
            let mark = if agent { mode.mark() } else { &icons::PROMPT };
            let side = if phone {
                t.space.touch_min
            } else {
                t.space.pointer_min
            };
            control.size(side, side).child(
                rune::icon(mark, t.icon.size.lg.min(side / 2.0))
                    .color(ink.paint())
                    .a11y_hidden(),
            )
        } else {
            control.px(t.space.s2).child(
                text(mode_name(agent))
                    .font(t.ty.caption.medium())
                    .color(ink.paint())
                    .a11y_hidden(),
            )
        };
        if active {
            super::lifted(control, t)
        } else {
            control
        }
    };
    let current = segment(
        el().key(format!("pane-mode-current{suffix}"))
            .role("label")
            .help(selected)
            .label(selected),
        native,
    );
    let other = segment(action.role("button"), !native);
    let halves = if native {
        [other, current]
    } else {
        [current, other]
    };
    rune::row()
        .key(format!("pane-mode{suffix}"))
        .role("group")
        .label("Pane view")
        .items_center()
        .radius(t.radius.lg)
        .fill(t.roles.layer.ground.paint())
        .border(t.space.hairline, t.roles.border.muted.paint())
        .children(halves)
}

/// The declared tool slugs phux bundles a logo for, each with its logo.
static LOGOS: [(&str, &Icon); 3] = [
    ("claude", &marks::CLAUDE),
    ("codex", &marks::CODEX),
    ("opencode", &marks::OPENCODE),
];

/// The bundled logo for the declared tool `slug`, if phux has one.
fn logo(slug: &str) -> Option<&'static Icon> {
    LOGOS
        .iter()
        .find(|(known, _)| *known == slug)
        .map(|(_, icon)| *icon)
}

/// Only declared kind slugs select a logo. Names, titles and folders never do.
fn icon(identity: &Identity) -> &'static Icon {
    match identity.tool.as_deref() {
        Some(tool) => logo(tool).unwrap_or(&icons::RESOURCE),
        None if identity.agent => &icons::RESOURCE,
        None => kind_icon(identity.kind),
    }
}

fn kind_icon(kind: ResourceKind) -> &'static Icon {
    match kind {
        ResourceKind::Terminal => &icons::PROMPT,
        ResourceKind::AccessibilityTree => &icons::TREE,
        ResourceKind::PixelSurface => &icons::WINDOW,
        ResourceKind::Document => &icons::DOCUMENT,
        _ => &icons::RESOURCE,
    }
}

fn glyph(identity: &Identity, t: &Tokens) -> El {
    glyph_at(identity, t.icon.size.md, t)
}

/// A declared tool without a bundled logo reads as its own initial, as an
/// app without an icon does, rather than a generic cube shared by every
/// other unknown program. Only the declared slug supplies it.
fn monogram(identity: &Identity) -> Option<String> {
    let tool = identity.tool.as_deref()?;
    if logo(tool).is_some() {
        return None;
    }
    let first = tool.chars().find(|c| c.is_alphanumeric())?;
    Some(first.to_uppercase().collect())
}

fn glyph_at(identity: &Identity, size: f32, t: &Tokens) -> El {
    glyph_in(identity, size, t.roles.text.dim.paint(), t)
}

fn glyph_in(identity: &Identity, size: f32, ink: Color, t: &Tokens) -> El {
    match (&identity.glyph, monogram(identity)) {
        (Some(glyph), _) => text(glyph.clone())
            .key("identity-declared-glyph")
            .font(t.ty.label)
            .color(ink),
        (None, Some(initial)) => text(initial)
            .key("identity-monogram")
            .font(t.ty.label.semibold())
            .color(ink),
        (None, None) => rune::icon(icon(identity), size)
            .key(icon(identity).name)
            .color(ink),
    }
}

/// A single pane's identity as a list row's leading mark: the glyph alone
/// at `size`, its state badge on the glyph's lower trailing corner, ringed
/// in `ground` (the surface under it) as a system badge sits on a symbol.
pub(in crate::ui) fn mark(
    identity: &Identity,
    mark: Mark,
    ground: Color,
    size: f32,
    t: &Tokens,
) -> El {
    el().size(size, size)
        .center()
        .a11y_hidden()
        .child(glyph_at(identity, size, t))
        .children(tells(mark).then(|| {
            let f = face(mark, t);
            state_badge(state_of(mark), f.icon, f.ink, ground, size, t)
        }))
}

/// The box an app tile stands in, its layers' offsets included: what any
/// other row's leading mark stands in too, so every row's words start on
/// the one column.
pub(in crate::ui) fn cell(t: &Tokens) -> El {
    el().size(t.space.s5 + t.space.s1, t.space.s5 + t.space.s0_5)
}

/// Where a sidebar row's words start from the list's edge: the row's
/// inset, the tile's cell and the gap after it. Headings and notes that
/// line up with rows read it here.
pub(in crate::ui) fn word_column(t: &Tokens) -> f32 {
    let m = super::Rhythm::List.metrics(t);
    m.pl + t.space.s5 + t.space.s1 + m.gap
}

/// `members` is actual tab membership, never session size or ancestry.
pub(in crate::ui) fn tile(
    identity: &Identity,
    mark: Mark,
    members: usize,
    ground: Color,
    t: &Tokens,
) -> El {
    let size = t.space.s5;
    let step = t.space.s0_5;
    let layers = members.saturating_sub(1).min(2);
    let mut base = cell(t).a11y_hidden();
    for layer in (1..=layers).rev() {
        let offset = if layer == 1 { step } else { t.space.s1 };
        base = base.child(
            el().pin(Some(offset), Some(offset), None, None)
                .size(size, size)
                .radius(t.radius.xs)
                .fill(ground)
                .border(t.space.hairline, t.roles.border.muted.paint())
                .key(format!("identity-layer-{layer}"))
                .inert(),
        );
    }
    let front = el()
        .size(size, size)
        .radius(t.radius.xs)
        .center()
        .child(glyph(identity, t));
    let front = if layers > 0 {
        front
            .fill(ground)
            .border(t.space.hairline, t.roles.border.muted.paint())
    } else {
        front
    };
    base.child(front)
        .children(tells(mark).then(|| badge(mark, ground, t)))
}

/// What colour `identity`'s app tile wears: its bundled brand, its
/// initial's palette colour, else its resource kind's.
fn tile_kind(identity: &Identity) -> TileKind<'_> {
    match identity.tool.as_deref() {
        Some(tool) if logo(tool).is_some() => TileKind::Tool(tool),
        Some(tool) if monogram(identity).is_some() => TileKind::Monogram(tool),
        Some(_) => TileKind::Other,
        None if identity.agent => TileKind::Other,
        None => match identity.kind {
            ResourceKind::Terminal => TileKind::Terminal,
            ResourceKind::Document => TileKind::Document,
            ResourceKind::AccessibilityTree => TileKind::Tree,
            ResourceKind::PixelSurface => TileKind::Surface,
            _ => TileKind::Other,
        },
    }
}

/// A row's app tile: the program's glyph on a rounded square in its own
/// colour (`tokens::identity`), a split's further panes as edges stacked
/// behind it, and its state's badge on the lower trailing corner, ringed
/// in `ground`. `members` is actual tab membership.
pub(in crate::ui) fn app(
    identity: &Identity,
    mark: Mark,
    members: usize,
    ground: Color,
    t: &Tokens,
) -> El {
    let size = t.space.s5;
    let paint = tile_face(tile_kind(identity), t);
    let layers = members.saturating_sub(1).min(2);
    let reach = if layers > 0 { t.space.s1 } else { t.space.s0 };
    let mut base = el().size(size + reach, size + reach).a11y_hidden();
    for layer in (1..=layers).rev() {
        let offset = if layer == 1 { t.space.s0_5 } else { t.space.s1 };
        base = base.child(
            el().pin(Some(offset), Some(offset), None, None)
                .size(size, size)
                .radius(t.radius.sm)
                .fill(ground)
                .border(t.space.hairline, t.roles.border.muted.paint())
                .key(format!("identity-layer-{layer}"))
                .inert(),
        );
    }
    let front = el()
        .key("identity-app-tile")
        .size(size, size)
        .radius(t.radius.sm)
        .center()
        .child(glyph_in(identity, t.icon.size.sm, paint.ink, t));
    let front = match paint.fill {
        Some(fill) => t.enamel(front.fill(fill)),
        None => front.border(t.space.hairline, paint.ink),
    };
    // The badge scales from the glyph a 14 point mark would be, so it
    // marks the tile's corner without covering its glyph.
    base.child(front.children(tells(mark).then(|| {
        let f = face(mark, t);
        state_badge(state_of(mark), f.icon, f.ink, ground, t.icon.size.md, t)
    })))
}

fn badge(mark: Mark, ground: Color, t: &Tokens) -> El {
    let f = face(mark, t);
    // Large text grows the glyph, never past the tile it marks.
    let glyph = t.icon.size.xs.min(t.space.s3);
    let diameter = glyph + t.space.s0_5;
    el().pin(None, None, Some(-t.space.s0_5), Some(-t.space.s0_5))
        .size(diameter, diameter)
        .radius(diameter / 2.0)
        .fill(ground)
        .center()
        .inert()
        .child(rune::icon(f.icon, glyph).color(f.ink))
}

/// A state's mark in a ring of `ground`, centred just inside the lower
/// trailing corner of the glyph it is pinned to, so it overlaps the glyph
/// as a system badge does without hiding it.
pub(in crate::ui) fn state_badge(
    state: State,
    icon: &'static Icon,
    ink: Color,
    ground: Color,
    of: f32,
    t: &Tokens,
) -> El {
    // At the 16 point glyph: a 10 point mark in a 12 point ring whose
    // centre is 2 points in from the corner. Everything scales with `of`.
    let edge = of / 8.0;
    let glyph = of * 0.625;
    let ring = glyph + edge;
    let out = -(ring / 2.0 - edge);
    let ring = el()
        .pin(None, None, Some(out), Some(out))
        .key("state-badge")
        .size(ring, ring)
        .radius(ring / 2.0)
        .fill(ground)
        .center()
        .inert()
        // The ring stays; its mark crossfades as the state changes.
        .child(super::motion::status_mark(
            rune::icon(icon, glyph).key(icon.name).color(ink),
            state,
            t,
        ));
    // It arrives as nothing, so its mark plays its own entrance.
    ring.transition(super::motion::holder(t.motion.select, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Desk;
    use crate::test_support::{drive::settle, runtime, ui_cycle::keys, window};

    #[test]
    fn declared_tools_and_resource_kinds_have_honest_fallbacks() {
        for dark in [true, false] {
            let rt = sheet(dark);
            assert_eq!(
                keys(rt.elements(), ""),
                [
                    "identity-layer-2",
                    "identity-layer-1",
                    "phux-identity-claude",
                    "identity-layer-1",
                    "phux-identity-codex",
                    "phux-identity-opencode",
                    "phux-prompt",
                    "phux-tree",
                    "phux-window",
                    "phux-document",
                    "phux-resource",
                ]
            );
        }
        let mut future = Identity::kind(ResourceKind::Terminal);
        future.tool = Some("future-tool".to_owned());
        assert_eq!(icon(&future).name, "phux-resource");
        future.tool = Some("-future-tool".to_owned());
        assert_eq!(monogram(&future).as_deref(), Some("F"));
        future.tool = Some("claude".to_owned());
        assert_eq!(monogram(&future), None);
        future.tool = Some("--".to_owned());
        assert_eq!(monogram(&future), None);
        let mut unnamed_kind = Identity::kind(ResourceKind::Terminal);
        unnamed_kind.agent = true;
        assert_eq!(icon(&unnamed_kind).name, "phux-resource");
    }

    fn sheet(dark: bool) -> rune::Runtime<Desk> {
        let mut desk = window();
        desk.sidebar_open = dark;
        let env = rune::Env::new(dark, 2.0);
        let mut rt = runtime(desk, identity_sheet, (320.0, 260.0), env);
        settle(&mut rt);
        rt
    }

    fn identity_sheet(desk: &Desk, _: &mut rune::Cx<Desk>) -> El {
        let t = super::super::tokens_for(desk.sidebar_open, None);
        let ground = t.roles.layer.sidebar.paint();
        let mut rows = rune::col()
            .w_full()
            .h_full()
            .fill(ground)
            .px(t.space.s2)
            .py(t.space.s2);
        let identities = [
            ("Claude", ResourceKind::Terminal, Some("claude"), 3),
            ("Codex", ResourceKind::Terminal, Some("codex"), 2),
            ("OpenCode", ResourceKind::Terminal, Some("opencode"), 1),
            ("Terminal", ResourceKind::Terminal, None, 1),
            ("Tree mirror", ResourceKind::AccessibilityTree, None, 1),
            ("Surface mirror", ResourceKind::PixelSurface, None, 1),
            ("Document", ResourceKind::Document, None, 1),
            (
                "Unknown kind (identity only)",
                ResourceKind::Unknown { tag: 90 },
                None,
                1,
            ),
        ];
        for (name, kind, tool, members) in identities {
            let mut identity = Identity::kind(kind);
            identity.tool = tool.map(str::to_owned);
            rows = rows.child(
                rune::row()
                    .min_h(t.space.row_h)
                    .gap(t.space.icon_gap)
                    .items_center()
                    .child(tile(&identity, Mark::None, members, ground, &t))
                    .child(text(name).font(t.ty.label).color(t.roles.text.text.paint())),
            );
        }
        rows
    }

    /// Fixed bundled SVGs exercise Rune's actual rasterizer in both appearances.
    /// Unknown is deliberately only an identity fixture, never a screen target.
    #[test]
    fn native_identity_visual_review_frames() {
        let gpu = crate::test_support::gpu();
        for dark in [true, false] {
            let mut rt = sheet(dark);
            assert!(rt.find("phux-identity-claude").is_some());
            assert!(rt.find("phux-identity-codex").is_some());
            assert!(rt.find("phux-identity-opencode").is_some());
            let pixels = crate::ui::offscreen_as_app(gpu, &mut rt, (640, 520));
            let ground = pixels[..4].to_vec();
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p.as_slice() != ground)
                    .count()
                    > 300
            );
            let mode = if dark { "dark" } else { "light" };
            let name = format!("native-identities-{mode}");
            crate::test_support::snap::png("identity", &name, (640, 520), &pixels);
        }
    }
}
