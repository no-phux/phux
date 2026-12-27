//! The shell's screens, in the phone's page tokens and grouped cards:
//! welcome, the computers list, review, enrolling and an unsaved pairing,
//! with a problem card over whichever is up. Keys start `handset-`.

use rune::{Cx, El, Tx, col, el, row, text};
use rune_kit::ButtonVariant;

use crate::desk::Desk;
use crate::handset::pairing::{PAIR_COMMAND, Problem, Stage};
use crate::handset::shell::Shell;
use crate::handset::store::Computer;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{Header, HeaderSize, Size, button, icons, pressable};

/// The widest the shell's column grows (an iPad's is centred).
const fn column_max() -> f32 {
    phux_design::tokens::LAYOUT.content_max.phone_column
}

const fn margin() -> f32 {
    crate::ui::tokens::phone::page_margin()
}

pub(crate) fn view(desk: &Desk, shell: &Shell, cx: &mut Cx<Desk>) -> El {
    crate::ui::tokens::phone::observe(cx);
    let t = super::page_tokens(desk);
    let t = &*t;
    cx.foreground(t.roles.text.text.paint());
    let [top, right, bottom, left] = cx.safe_area();
    let bottom = bottom.max(cx.keyboard_inset());
    let body = col()
        .key("handset-body")
        .w_full()
        .max_w(column_max())
        .px(margin())
        .pt(t.space.s2)
        .pb(t.space.s6)
        .gap(t.space.s4)
        .child(header(shell, t))
        .children(shell.problem().map(|problem| problem_card(problem, t)))
        .children(screen(shell, t));
    let scroller = col()
        .key("handset-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_margin(t.space.s6)
        .child(body);
    col()
        .key("handset")
        .w_full()
        .h_full()
        .fill(t.roles.layer.ground.paint())
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .child(scroller)
}

/// The page's title and, while a computer is open, the round close back
/// to its terminal.
fn header(shell: &Shell, t: &Tokens) -> El {
    let title = match (&shell.flow.stage, shell.current.is_some()) {
        (Stage::Welcome, true) => "Change computer",
        (Stage::Welcome, false) if !shell.computers.is_empty() => "Your computers",
        (Stage::Welcome, false) => "Connect a computer",
        _ => "Pair this phone",
    };
    let close = shell.current.is_some().then(|| {
        pressable("handset-close", t)
            .size(t.space.touch_min, t.space.touch_min)
            .radius(t.radius.full)
            .continuous_corners()
            .fill(t.roles.layer.raised.paint())
            .center()
            .label("Close")
            .focusable(true)
            .on_press(Desk::handset_close)
            .child(
                rune::icon(&icons::CLOSE, t.icon.grid)
                    .color(t.roles.text.text.paint())
                    .a11y_hidden(),
            )
    });
    row()
        .key("handset-header")
        .w_full()
        .min_h(t.space.touch_min)
        .gap(t.space.s2)
        .items_center()
        .child(
            Header::new(HeaderSize::Page, title)
                .build(t)
                .key("handset-title")
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(close)
}

fn screen(shell: &Shell, t: &Tokens) -> Vec<El> {
    match &shell.flow.stage {
        Stage::Welcome if shell.computers.is_empty() || shell.adding => welcome(shell, t),
        Stage::Welcome => computers(shell, t),
        Stage::Review(invite) => vec![
            hero(
                "handset-review",
                &format!("Pair with {}?", invite.name),
                &format!(
                    "This phone will connect to {}. Only continue if that's your computer.",
                    invite.host
                ),
                t,
            ),
            primary("handset-confirm", "Pair & Connect", t).on_press(Desk::handset_confirm),
            quiet("handset-cancel", "Cancel", t).on_press(Desk::handset_cancel),
        ],
        Stage::Enrolling(invite, code) => vec![
            hero(
                "handset-enrolling",
                &format!("Pairing with {}\u{2026}", invite.name),
                &code.as_ref().map_or_else(
                    || "Giving this phone its own key. This takes a few seconds.".to_owned(),
                    |code| format!("Confirm this code on your computer: {code}"),
                ),
                t,
            )
            .role("status"),
            quiet("handset-cancel", "Cancel", t).on_press(Desk::handset_cancel),
        ],
        Stage::Finish { name, .. } => vec![
            hero(
                "handset-finish",
                "Almost there",
                &format!("{name} paired this phone, but its key wasn't saved."),
                t,
            ),
            primary("handset-retry", "Try Again", t).on_press(Desk::handset_confirm),
            quiet("handset-cancel", "Cancel", t).on_press(Desk::handset_cancel),
        ],
    }
}

/// What to run on the computer, and the way to bring its link here.
fn welcome(shell: &Shell, t: &Tokens) -> Vec<El> {
    let (title, detail) = if shell.computers.is_empty() {
        (
            "Your panes, wherever you are",
            "Keep your panes running on your computer. Open them here.",
        )
    } else {
        (
            "Pair another computer",
            "Pairing gives this phone its own key for that computer.",
        )
    };
    let steps = card(
        [col()
            .w_full()
            .padding(t.space.s4)
            .gap(t.space.s2)
            .child(dim("On your computer, run", t))
            .child(
                text(PAIR_COMMAND)
                    .key("handset-command")
                    .font(t.phone.body.machine())
                    .color(t.roles.text.text.paint())
                    .selectable(true),
            )
            .child(dim(
                "Then scan the QR code it shows with this phone's camera, or copy its link and \
                 paste it here.",
                t,
            ))],
        t,
    );
    let mut parts = vec![
        hero("handset-welcome", title, detail, t),
        steps,
        primary("handset-paste", "Paste pairing link", t)
            .on_press(|_: &mut Desk, tx: &mut Tx| crate::handset::shell::paste(tx)),
    ];
    if shell.adding {
        parts.push(
            quiet("handset-back", "Back to your computers", t)
                .on_press(|d: &mut Desk, _: &mut Tx| d.handset_add(false)),
        );
    } else if shell.current.is_none() && shell.computers.is_empty() {
        parts.push(quiet("handset-demo", "Look around first", t).on_press(Desk::handset_demo));
    }
    parts
}

/// Every saved computer: the open one marked, the others open on a tap
/// and can be forgotten.
fn computers(shell: &Shell, t: &Tokens) -> Vec<El> {
    let rows = shell
        .computers
        .iter()
        .map(|computer| computer_row(shell, computer, t));
    let mut parts = vec![
        dim(
            if shell.current.is_some() {
                "Tap a computer to switch to it. Pairing another adds it here."
            } else {
                "Tap a computer to open its panes."
            },
            t,
        ),
        card(rows, t),
    ];
    if let Some(endpoint) = &shell.forgetting
        && let Some(computer) = shell.computers.iter().find(|c| &c.endpoint == endpoint)
    {
        parts.push(forget_confirmation(computer, t));
    }
    parts.push(
        button(
            "handset-add",
            "Pair another computer",
            ButtonVariant::Outline,
            Size::HERO.touch(true),
            t,
        )
        .w_full()
        .on_press(|d: &mut Desk, _: &mut Tx| d.handset_add(true)),
    );
    parts
}

fn computer_row(shell: &Shell, computer: &Computer, t: &Tokens) -> El {
    let open = shell.current.as_deref() == Some(computer.endpoint.as_str());
    let label = computer.label();
    let detail = if open {
        "Open on this phone".to_owned()
    } else {
        computer.host()
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(t.space.s0_5)
        .child(
            text(label.clone())
                .font(t.phone.body)
                .color(t.roles.text.text.paint())
                .wrap_anywhere(),
        )
        .child(
            text(detail.clone())
                .font(t.phone.caption.host(&detail))
                .color(t.roles.text.dim.paint())
                .wrap_anywhere(),
        )
        .a11y_hidden();
    let mark = rune::icon(&icons::MACHINES, t.icon.grid)
        .color(if open {
            t.roles.accent.accent_text.paint()
        } else {
            t.roles.text.dim.paint()
        })
        .a11y_hidden();
    let endpoint = computer.endpoint.clone();
    let target = pressable(format!("handset-computer-{}", computer.key_id), t)
        .grow(1.0)
        .min_w(0.0)
        .min_h(t.space.touch_min)
        .px(t.space.s4)
        .py(t.space.s2)
        .gap(t.space.s3)
        .items_center()
        .label(format!("{label}, {detail}"))
        .focusable(true)
        .on_press(move |d: &mut Desk, tx: &mut Tx| d.handset_choose(&endpoint, tx))
        .child(mark)
        .child(words);
    let forget = (!open).then(|| {
        let endpoint = computer.endpoint.clone();
        button(
            format!("handset-forget-{}", computer.key_id),
            "Forget",
            ButtonVariant::Ghost,
            Size::SMALL.touch(true),
            t,
        )
        .mr(t.space.s2)
        .on_press(move |d: &mut Desk, _: &mut Tx| d.handset_forget(Some(&endpoint), false))
    });
    row().w_full().items_center().child(target).children(forget)
}

fn forget_confirmation(computer: &Computer, t: &Tokens) -> El {
    let name = computer.label();
    let endpoint = computer.endpoint.clone();
    card(
        [col()
            .key("handset-forget-confirm")
            .w_full()
            .padding(t.space.s4)
            .gap(t.space.s3)
            .child(
                Header::new(HeaderSize::Panel, format!("Forget {name}?"))
                    .detail(format!(
                        "This phone removes its key for {name}. To use it again, pair it again."
                    ))
                    .build(t),
            )
            .child(
                row()
                    .w_full()
                    .gap(t.space.s2)
                    .child(
                        button(
                            "handset-forget-yes",
                            "Forget",
                            ButtonVariant::Danger,
                            Size::LARGE.touch(true),
                            t,
                        )
                        .grow(1.0)
                        .on_press(move |d: &mut Desk, _: &mut Tx| {
                            d.handset_forget(Some(&endpoint), true);
                        }),
                    )
                    .child(
                        button(
                            "handset-forget-no",
                            "Cancel",
                            ButtonVariant::Outline,
                            Size::LARGE.touch(true),
                            t,
                        )
                        .grow(1.0)
                        .on_press(|d: &mut Desk, _: &mut Tx| d.handset_forget(None, false)),
                    ),
            )],
        t,
    )
}

fn problem_card(problem: &Problem, t: &Tokens) -> El {
    card(
        [col()
            .key("handset-problem")
            .w_full()
            .padding(t.space.s4)
            .gap(t.space.s2)
            .role("alert")
            .child(
                Header::new(HeaderSize::Panel, problem.title.clone())
                    .detail(problem.message.clone())
                    .build(t),
            )
            .child(
                button(
                    "handset-problem-ok",
                    "OK",
                    ButtonVariant::Ghost,
                    Size::SMALL.touch(true),
                    t,
                )
                .on_press(Desk::handset_dismiss_problem),
            )],
        t,
    )
}

/// A stage's one question or statement, centred above its buttons so it
/// cannot be mistaken for a list row.
fn hero(key: &str, title: &str, detail: &str, t: &Tokens) -> El {
    col()
        .key(key)
        .w_full()
        .items_center()
        .pt(t.space.s6)
        .pb(t.space.s2)
        .gap(t.space.s2)
        .child(
            el().size(t.space.s12, t.space.s12).center().child(
                rune::icon(&icons::MACHINES, t.icon.size.lg)
                    .color(t.roles.text.dim.paint())
                    .a11y_hidden(),
            ),
        )
        .child(
            text(title.to_owned())
                .font(t.phone.lead.semibold())
                .color(t.roles.text.text.paint())
                .role("heading")
                .align(rune::Align::Center)
                .wrap_anywhere(),
        )
        .child(
            text(detail.to_owned())
                .font(t.phone.body)
                .color(t.roles.text.dim.paint())
                .align(rune::Align::Center)
                .wrap(),
        )
}

fn dim(words: &str, t: &Tokens) -> El {
    text(words.to_owned())
        .font(t.phone.body)
        .color(t.roles.text.dim.paint())
        .wrap()
}

/// The stage's one way on: filled, full width.
fn primary(key: &str, label: &str, t: &Tokens) -> El {
    button(key, label, ButtonVariant::Submit, Size::HERO.touch(true), t).w_full()
}

fn quiet(key: &str, label: &str, t: &Tokens) -> El {
    button(key, label, ButtonVariant::Ghost, Size::LARGE.touch(true), t).w_full()
}

/// A grouped surface: `rows` edge to edge on one raised card.
fn card(rows: impl IntoIterator<Item = El>, t: &Tokens) -> El {
    let mut surface = col()
        .w_full()
        .radius(t.radius.lg)
        .continuous_corners()
        .clip_rounded(t.radius.lg)
        .fill(t.roles.layer.raised.paint());
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            surface = surface.child(
                el().w_full()
                    .h(t.space.hairline)
                    .fill(t.roles.border.muted.paint())
                    .a11y_hidden(),
            );
        }
        surface = surface.child(row);
    }
    surface
}
