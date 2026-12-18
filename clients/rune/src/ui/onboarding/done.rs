//! The last step: an agent to start, keys worth knowing, then a session.

use super::*;
use crate::ui::tokens::Voice;

/// Three keys worth knowing, from the keymap Rune runs.
const KEYS: [Shortcut; 3] = [
    Shortcut::Palette,
    Shortcut::SwitchSession,
    Shortcut::SplitRight,
];

/// A single-column card whose rows pad themselves.
fn list_card(t: &Tokens) -> El {
    card(CardSize::Flush, t).w_full().max_w(GEOMETRY.list_max)
}

/// On by default: without it a reboot, or often a logout, ends every session.
fn keep_alive(desk: &Desk, t: &Tokens) -> El {
    let toggle = crate::ui::settings::Toggle {
        key: "onboarding-keep-alive",
        title: "Keep sessions running after logout and reboot",
        detail: "Runs phux as a systemd user service.",
        on: desk.onboarding.keep_alive,
        press: Desk::toggle_keep_alive,
        enabled: true,
    };
    list_card(t).child(crate::ui::settings::toggle(toggle, t))
}

/// Start an agent found here, so the first run ends with one at work; with
/// none, the short tour instead of a dead end.
fn start_agent(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let panel = list_card(t)
        .key("done-agents")
        .padding(s.s4)
        .gap(s.s3)
        .items_center();
    let found = match &desk.onboarding.skills {
        Probe::Asking => {
            return panel.child(note(
                "Looking for agents on this computer…",
                Align::Center,
                t,
            ));
        }
        Probe::Ready(skills) => words::starters(skills),
        Probe::Unsupported | Probe::Failed(_) => Vec::new(),
    };
    if found.is_empty() {
        return panel
            .child(note(
                "No coding agents found on this computer. You can open a pane now, \
                 or take a quick tour of the controls.",
                Align::Center,
                t,
            ))
            .child(quiet("done-tour", "Take a quick tour", t).on_press(Desk::take_the_tour));
    }
    let buttons = found.into_iter().map(|id| {
        quiet(
            format!("done-agent-{id}"),
            format!("Start {}", words::agent_name(id)),
            t,
        )
        .on_press(move |d: &mut Desk| d.start_agent(id))
    });
    panel
        .child(note(
            "Start a coding agent with the phux skill. Follow its status in the sidebar.",
            Align::Center,
            t,
        ))
        .child(
            row()
                .gap(s.s2)
                .flex_wrap()
                .justify_center()
                .children(buttons),
        )
}

/// The brand fox with the done mark on its shoulder.
fn mark(desk: &Desk, t: &Tokens) -> El {
    let done = t.status.tone(phux_design::Tone::Done).ink;
    let side = t.icon.button.md;
    // The mark sits a step in from the fox's corner.
    let at = GEOMETRY.fox_done - side - t.space.s1;
    el().size(GEOMETRY.fox_done, GEOMETRY.fox_done)
        .child(art(desk.fox_image(), GEOMETRY.fox_done))
        .child(
            el().absolute(at, at)
                .size(side, side)
                .radius(t.radius.full)
                .center()
                .fill(done)
                .child(rune::icon(&icons::CHECK, t.icon.grid).color(crate::theme::on_fill(done))),
        )
        .a11y_hidden()
}

pub(super) fn done(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let mut list = list_card(t);
    for (at, command) in KEYS.into_iter().filter_map(keys::command).enumerate() {
        if at > 0 {
            list = list.child(crate::ui::Rule::Strong.inset(s.s3, t));
        }
        list = list.child(
            row()
                .key(format!("done-key-{at}"))
                .w_full()
                .min_h(s.touch_min)
                .px(s.s3)
                .items_center()
                .label(format!(
                    "{}, {}",
                    command.title,
                    desk.features.keys.hint(command.action)
                ))
                .child(
                    text(command.title)
                        .font(t.ty.label)
                        .color(t.roles.text.text.paint())
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap()
                        .a11y_hidden(),
                )
                .child(crate::ui::keycaps(
                    &desk.features.keys.keycaps(command.action),
                    t,
                )),
        );
    }
    col()
        .w_full()
        .gap(s.s4)
        .items_center()
        .child(mark(desk, t))
        .child(
            text("You're ready to start")
                .font(t.ty.display.medium())
                .color(t.roles.text.text.paint())
                .align(Align::Center)
                .role("heading")
                .level(1)
                .wrap(),
        )
        .children(words::KEEP_ALIVE.then(|| keep_alive(desk, t)))
        .child(
            button(
                "onboarding-start",
                "Open a pane",
                ButtonVariant::Submit,
                Size::HERO,
                t,
            )
            .on_press(Desk::start_using),
        )
        .child(start_agent(desk, t))
        .child(
            col()
                .w_full()
                .max_w(GEOMETRY.list_max)
                .gap(s.s2)
                .child(level_heading(Level::Section, "Keyboard shortcuts", false, t).px(s.s3))
                .child(list),
        )
        // Optional: the phone app, from the same screen Settings shows.
        .child(list_card(t).child(crate::ui::pair::panel(desk, t, false)))
}
