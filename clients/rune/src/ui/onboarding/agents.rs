//! The Agents step (and permissions, on macOS); the grant sheet is `grant`.

use super::*;

/// One of the Agents step's cards: the shared normal card, a fixed width.
fn agent_card(
    key: &'static str,
    glyph: &'static rune::Icon,
    title: &'static str,
    t: &Tokens,
) -> El {
    card(CardSize::Normal, t)
        .key(key)
        .w(GEOMETRY.card_w)
        .min_h(GEOMETRY.card_min_h)
        .gap(t.space.s3)
        .items_center()
        .child(tile(glyph, GEOMETRY.card_tile, t))
        .child(
            level_heading(Level::Card, title, false, t)
                .align(Align::Center)
                .wrap(),
        )
}

fn skill_card(desk: &Desk, t: &Tokens) -> El {
    let ob = &desk.onboarding;
    let card = agent_card("onboarding-skill", &icons::PUZZLE, "phux agent skill", t)
        .child(neutral_badge(t, "Recommended"))
        .child(note(
            "Teaches your agents to drive phux: sessions, panes and asks.",
            Align::Center,
            t,
        ))
        .child(el().grow(1.0));
    let skills = match &ob.skills {
        Probe::Asking => return card.child(note("Checking…", Align::Center, t)),
        Probe::Unsupported => return card.child(note(UPDATE, Align::Center, t)),
        Probe::Failed(why) => {
            return card
                .child(note(why.clone(), Align::Center, t))
                .child(quiet("onboarding-install", "Try again", t).on_press(Desk::install_skill));
        }
        Probe::Ready(skills) => skills,
    };
    if ob.installing {
        return card.child(note("Installing…", Align::Center, t));
    }
    // With no agent installed yet, the shared skill setup writes still counts.
    let mut wanted: Vec<_> = skills.iter().filter(|s| s.detected).collect();
    if wanted.is_empty() {
        wanted = skills.iter().filter(|s| s.installed()).collect();
    }
    let all = !wanted.is_empty() && wanted.iter().all(|s| s.installed());
    let rows = wanted.iter().filter(|_| !all).map(|skill| {
        let state = if skill.installed() {
            text(skill.label())
                .font(t.ty.caption)
                .color(t.status.tone(phux_design::Tone::Done).ink)
        } else {
            text(skill.label())
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
        };
        row()
            .w_full()
            .gap(t.space.icon_gap)
            .child(
                text(words::agent_name(&skill.agent))
                    .font(t.ty.label)
                    .color(t.roles.text.text.paint()),
            )
            .child(el().grow(1.0))
            .child(
                state
                    .truncate()
                    .help(skill.hook_detail().unwrap_or_default()),
            )
    });
    let card = card.children(rows);
    if all {
        card.child(good("Installed", t))
    } else {
        card.child(quiet("onboarding-install", "Install skill", t).on_press(Desk::install_skill))
    }
}

/// Opt-in: it adds a line to the shell rc, so it is never the accent.
fn shim_card(desk: &Desk, t: &Tokens) -> El {
    let card = agent_card("onboarding-shims", &icons::WINDOW, "Open agents in phux", t)
        .child(note(
            "Plain claude, codex, opencode and pi start inside phux. Adds one line to your shell config.", Align::Center,
            t,
        ))
        .child(el().grow(1.0));
    match &desk.onboarding.shims {
        None => card.child(quiet("onboarding-shim", "Set up", t).on_press(Desk::install_shims)),
        Some(Probe::Asking) => card.child(note("Setting up…", Align::Center, t)),
        Some(Probe::Unsupported) => card.child(note(UPDATE, Align::Center, t)),
        Some(Probe::Failed(why)) => card
            .child(note(why.clone(), Align::Center, t))
            .child(quiet("onboarding-shim", "Try again", t).on_press(Desk::install_shims)),
        Some(Probe::Ready(agents)) if agents.is_empty() => {
            card.child(note("No agents found on this computer.", Align::Center, t))
        }
        Some(Probe::Ready(agents)) => card
            .child(note(
                format!("{}. Open a new pane to use them.", agents.join(", ")),
                Align::Center,
                t,
            ))
            .child(good("Set up", t)),
    }
}

fn permissions_card(desk: &Desk, t: &Tokens) -> El {
    let card = agent_card(
        "onboarding-permissions",
        &icons::HAND,
        "System permissions",
        t,
    );
    let ob = &desk.onboarding;
    // Granted, but not in the panes until the server restarts.
    let apply = (ob.permissions.ready()).is_some_and(crate::onboarding::Permissions::needs_apply);
    let card = match &ob.permissions {
        Probe::Asking => card.child(tone_badge(t, State::Working, Some("Checking…".to_owned()))),
        Probe::Ready(perms) if apply && perms.missing().is_none() => card.child(tone_badge(
            t,
            State::NeedsYou,
            Some("Restart to apply".to_owned()),
        )),
        Probe::Ready(perms) => {
            let state = if perms.missing().is_none() {
                State::Done
            } else {
                State::NeedsYou
            };
            card.child(tone_badge(t, state, Some(perms.progress())))
        }
        Probe::Unsupported | Probe::Failed(_) => card,
    };
    let card = card
        .child(note(
            "Grant access for the tasks you want agents to perform.",
            Align::Center,
            t,
        ))
        .child(el().grow(1.0));
    match &ob.permissions {
        Probe::Unsupported => card.child(note(UPDATE, Align::Center, t)),
        Probe::Failed(why) => card.child(note(why.clone(), Align::Center, t)),
        Probe::Ready(perms) if perms.missing().is_none() && apply => {
            card.child(quiet("onboarding-grant", "Apply…", t).on_press(Desk::open_grant_sheet))
        }
        Probe::Ready(perms) if perms.missing().is_none() => card.child(good("All granted", t)),
        _ => card.child(quiet("onboarding-grant", "Grant…", t).on_press(Desk::grant_all)),
    }
}

pub(super) fn agents(desk: &Desk, t: &Tokens) -> El {
    col()
        .w_full()
        .items_center()
        .gap(t.space.s5)
        .child(heading(
            &icons::PUZZLE,
            words::PROMISE.agents_title,
            words::PROMISE.agents_lead,
            t,
        ))
        .child(
            row()
                .gap(t.space.s4)
                .flex_wrap()
                .justify_center()
                .child(skill_card(desk, t))
                .child(shim_card(desk, t))
                .children(PERMISSIONS.then(|| permissions_card(desk, t))),
        )
}
