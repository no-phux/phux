//! The machines sheet, and the sidebar control that opens it.
//!
//! Machine rows are OWN rows on tokens (kit `List` is label-only);
//! their actions are kit buttons; the colour swatches are a radio group.

use super::tokens::layout::MACHINES as GEOMETRY;
use crate::ui::tokens::Voice;
use rune::{Color, El, col, el, row, text, text_input};
use rune_kit::ButtonVariant;

use super::tokens::{Paint, SheetWidth, Tokens};
use super::{
    Button, Field, Level, ListRow, Rhythm, Sheet, Size, button, grown, heading, pressable,
};
use crate::desk::Desk;
use crate::desk::machines::ssh::Offered;
use crate::desk::phone::dismiss::Bottom;
use crate::host_color;
use crate::machines::{Host, LOCAL, Peer};
use phux_config_core::host_color::PALETTE;

mod checklist;
mod offer;
use offer::offer;
#[cfg(test)]
mod tests;

pub(super) fn switch(desk: &Desk, p: &Tokens) -> El {
    switch_at("machine-switch", desk, p)
}

/// The host switch under `key`: the folded title bar draws one while the
/// sidebar's, slid away, keeps its own.
pub(super) fn switch_at(key: &'static str, desk: &Desk, p: &Tokens) -> El {
    let t = p;
    let s = &t.space;
    pressable(key, t)
        .min_h(s.pointer_min)
        .px(s.s1)
        .gap(s.s2)
        .radius(t.radius.sm)
        .min_w(0.0)
        .items_center()
        .focusable(true)
        .label(format!("Host: {}", desk.machines.label()))
        .on_press(|d: &mut Desk| d.toggle_machines())
        .child(el().w(s.s6).center().child(host_color::dot(
            desk.machines.label(),
            super::state_marks::dot_size(t),
            t.roles.layer.sidebar.paint(),
        )))
        .child(
            text(desk.machines.label().to_owned())
                .key("machine-switch-name")
                .font(t.ty.label.semibold().host(desk.machines.label()))
                .color(t.roles.text.text.paint())
                .truncate()
                .a11y_hidden(),
        )
        .help("Choose a host")
}

/// A small action in a row: a kit ghost button, in the Tab order; on a
/// phone a whole touch target (§1.6).
fn chip(
    label: &'static str,
    key: String,
    phone: bool,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    button(
        key,
        label,
        ButtonVariant::Ghost,
        Size::SMALL.touch(phone),
        t,
    )
    .on_press(press)
}

/// A destructive action: the kit danger button, a chip's size.
fn danger(
    label: &'static str,
    key: String,
    phone: bool,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    button(key, label, t.danger_button(), Size::SMALL.touch(phone), t).on_press(press)
}

/// Opens or closes the machine's What works here.
fn works(machine: Option<String>, phone: bool, t: &Tokens) -> El {
    let key = format!("machine-works-{}", machine.as_deref().unwrap_or(LOCAL));
    chip("What works", key, phone, t, move |d: &mut Desk| {
        d.toggle_checklist(machine.clone());
    })
}

/// What the current machine's row says: how the connection is, and a way
/// to retry when it's down. Down is the `failed` tone with the word `lost`
/// when the link is gone; coming up is the `working` tone, and offers Retry
/// only once the wait is long enough to notice.
fn current_state(desk: &Desk, t: &Tokens) -> Vec<El> {
    use phux_design::State;
    let word = desk.link_word();
    let state = desk.link_state();
    if state == State::Done {
        let color = host_color::on(desk.machines.label(), t.roles.layer.raised.paint());
        return vec![text(word).font(t.ty.caption).color(color)];
    }
    let working = state == State::Working;
    let badge = if working { State::Working } else { State::Lost };
    let mut marks = vec![super::badge::tone_badge(t, badge, Some(word.to_owned()))];
    if working && !desk.connection_wait_is_slow() {
        return marks;
    }
    marks.push(chip(
        "Retry",
        "machine-retry".to_owned(),
        desk.phone.is_some(),
        t,
        Desk::reconnect,
    ));
    marks
}

/// A registered machine's removal, asked once.
fn removal(name: &str, desk: &Desk, t: &Tokens) -> Vec<El> {
    let phone = desk.phone.is_some();
    if desk.machines.removing.as_deref() != Some(name) {
        let held = name.to_owned();
        let ask = move |d: &mut Desk| d.ask_remove(Some(held.clone()));
        return vec![chip(
            "Remove",
            format!("machine-remove-{name}"),
            phone,
            t,
            ask,
        )];
    }
    let held = name.to_owned();
    vec![
        danger(
            "Remove for good",
            format!("machine-remove-yes-{name}"),
            phone,
            t,
            move |d: &mut Desk| d.remove_machine(held.clone()),
        ),
        chip(
            "Keep",
            format!("machine-remove-no-{name}"),
            phone,
            t,
            |d: &mut Desk| d.ask_remove(None),
        ),
    ]
}

/// The row's colour, pressed to show the swatches.
fn color_button(name: &str, phone: bool, t: &Tokens) -> El {
    let held = name.to_owned();
    let side = if phone {
        t.space.touch_min
    } else {
        t.space.pointer_min
    };
    pressable(format!("machine-color-{name}"), t)
        .size(side, side)
        .radius(t.radius.full)
        .center()
        .focusable(true)
        .label(format!("Colour for {name}"))
        .on_press(move |d: &mut Desk| d.pick_color(Some(held.clone())))
        .child(host_color::dot(
            name,
            t.space.s3,
            t.roles.layer.raised.paint(),
        ))
}

/// Every palette swatch and Auto under the row whose colour is being
/// picked: a radio group, each swatch a focusable radio named by its
/// colour; the current pick wears the focus-weight ring in `text`.
fn picker(name: &str, desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.machines.picking.as_deref() != Some(name) {
        return None;
    }
    let s = &t.space;
    let r = &t.roles;
    let (rgb, picked) = host_color::entry(name);
    let mut group = row()
        .key(format!("machine-swatches-{name}"))
        .w_full()
        .pb(s.s1)
        .gap(s.icon_gap)
        .items_center()
        .flex_wrap()
        .role("radiogroup")
        .label(format!("Colour for {name}"));
    group = if desk.phone.is_some() {
        // Align the choices' touch targets with the host's colour control,
        // not the desktop's nested text column.
        group.px(Rhythm::list(true).metrics(t).pl)
    } else {
        group.pl(GEOMETRY.nested)
    };
    // A scaled swatch must fit inside its own touch target, not its neighbours'.
    let side = if desk.phone.is_some() {
        grown(t.ty.caption, s.icon_gap)
            .max(s.touch_min)
            .max(t.icon.size.md + s.s2)
    } else {
        s.pointer_min
    };
    for (i, (id, hex)) in PALETTE.iter().enumerate() {
        let held = name.to_owned();
        let on = picked && *hex == rgb;
        group = group.child(
            pressable(format!("machine-swatch-{name}-{id}"), t)
                .size(side, side)
                .radius(t.radius.full)
                .center()
                .border(
                    s.focus_ring.width,
                    if on {
                        r.text.text.paint()
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .focusable(true)
                .role("radio")
                .checked(on)
                .label((*id).to_owned())
                .on_press(move |d: &mut Desk| d.recolor_machine(held.clone(), id))
                .child(
                    el().size(t.icon.size.md, t.icon.size.md)
                        .radius(t.radius.full)
                        .fill(host_color::swatch(i, r.layer.raised.paint())),
                ),
        );
    }
    let held = name.to_owned();
    let auto = pressable(format!("machine-swatch-{name}-auto"), t)
        .px(s.s2)
        .min_w(side)
        .min_h(side)
        .radius(t.radius.full)
        .items_center()
        .border(
            s.hairline,
            if picked {
                r.border.control.paint()
            } else {
                r.text.text.paint()
            },
        )
        .focusable(true)
        .role("radio")
        .checked(!picked)
        .label("Auto")
        .on_press(move |d: &mut Desk| d.recolor_machine(held.clone(), "auto"))
        .child(
            text("Auto")
                .font(t.ty.caption)
                .color(r.text.text.paint())
                .a11y_hidden(),
        );
    Some(group.child(auto))
}

/// A machine's row, named in a machine's voice; `current` is the window's
/// own machine, drawn selected. Recovery and management actions need
/// another line on a narrow phone, not a smaller label or a target
/// clipped beyond the sheet.
fn row_shell(key: String, name: &str, current: bool, phone: bool) -> ListRow {
    let row = ListRow::new(key, name, Rhythm::list(phone))
        .machine()
        .selected(current);
    if phone { row.wrapping() } else { row }
}

fn local_machine(desk: &Desk, t: &Tokens) -> El {
    let current = desk.machines.current.is_none();
    let phone = desk.phone.is_some();
    let row = row_shell(format!("machine-{LOCAL}"), LOCAL, current, phone)
        .on_press(|d: &mut Desk| d.switch_machine(None))
        .leading(color_button(LOCAL, phone, t))
        .trailing(works(None, phone, t));
    trailing_all(
        row,
        current
            .then(|| current_state(desk, t))
            .into_iter()
            .flatten(),
    )
    .build(t)
}

/// `row` with each of `parts` on its trailing edge.
fn trailing_all(row: ListRow, parts: impl IntoIterator<Item = El>) -> ListRow {
    parts.into_iter().fold(row, ListRow::trailing)
}

fn machine(host: &Host, desk: &Desk, t: &Tokens) -> El {
    let host_name = host.name.clone();
    let current = desk.machines.current.as_ref() == Some(&host.name);
    let held = host_name.clone();
    let (paused, pausing) = (host.paused, host_name.clone());
    let detail = |words: &'static str| {
        text(words)
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
    };
    let phone = desk.phone.is_some();
    let shell = row_shell(format!("machine-{host_name}"), &host_name, current, phone);
    // A paused machine is not dialed, so its row opens nothing.
    let shell = if paused {
        shell
    } else {
        shell.on_press(move |d: &mut Desk| d.switch_machine(Some(held.clone())))
    };
    let shell = shell
        .leading(color_button(&host_name, phone, t))
        .trailing(host.ssh_only.then(|| detail("over ssh")))
        .trailing(paused.then(|| detail("paused")))
        .trailing(
            (current || !paused && !host.ssh_only)
                .then(|| works(Some(host_name.clone()), phone, t)),
        )
        .trailing(chip(
            if paused { "Resume" } else { "Pause" },
            format!("machine-pause-{host_name}"),
            phone,
            t,
            move |d: &mut Desk| d.pause_machine(pausing.clone(), !paused),
        ));
    let shell = trailing_all(
        shell,
        current
            .then(|| current_state(desk, t))
            .into_iter()
            .flatten(),
    );
    trailing_all(shell, removal(&host_name, desk, t)).build(t)
}

fn peer(peer: &Peer, phone: bool, t: &Tokens) -> El {
    let held = peer.clone();
    let key = format!("peer-{}", peer.name);
    // Offline, it has nothing to press: the disabled row.
    let shell = row_shell(key, &peer.name, false, phone)
        .on_press(move |d: &mut Desk| d.add_peer(&held))
        .disabled(!peer.online);
    let (word, ink) = if peer.online {
        ("Set up", t.roles.accent.accent_text)
    } else {
        ("offline", t.roles.text.faint)
    };
    shell
        .trailing(text(word).font(t.ty.caption).color(ink.paint()))
        .build(t)
}

fn ssh_host(alias: &str, desk: &Desk, t: &Tokens) -> El {
    let held = alias.to_owned();
    let r = &t.roles;
    let word = match desk.machines.offer_state(alias) {
        Offered::Waiting => text("Waiting").font(t.ty.caption).color(r.text.dim.paint()),
        Offered::Running(_) => super::badge::tone_badge(
            t,
            phux_design::State::Working,
            Some("Setting up…".to_owned()),
        ),
        Offered::Failed(_) => {
            super::badge::tone_badge(t, phux_design::State::Failed, Some("Try again".to_owned()))
        }
        _ => text("Set up")
            .font(t.ty.caption)
            .color(r.accent.accent_text.paint()),
    };
    row_shell(
        format!("ssh-host-{alias}"),
        alias,
        false,
        desk.phone.is_some(),
    )
    .on_press(move |d: &mut Desk| d.add_ssh_host(&held))
    .trailing(word)
    .build(t)
}

fn setup_action(desk: &Desk, t: &Tokens) -> El {
    let ready = desk.can_setup_machine();
    let action = Button::new(
        "machine-add",
        "Set up",
        ButtonVariant::Submit,
        Size::LARGE.touch(desk.phone.is_some()),
    )
    .disabled(!ready)
    .build(t);
    if ready {
        action.on_press(|d: &mut Desk| d.add_typed_machine())
    } else {
        // A tap still belongs to the painted control, not the field's blur
        // or the terminal behind the sheet. Disabled El handlers must be absent.
        action
            .hit()
            .keeps_text_selection()
            .cursor(rune::Cursor::Default)
    }
}

/// The address field, and the step's one primary action.
fn field(desk: &Desk, t: &Tokens) -> El {
    let r = &t.roles;
    let phone = desk.phone.is_some();
    let font = t.ty.body.machine();
    let input = text_input(&desk.machines.field, font)
        .key("machine-field")
        .label("Computer SSH address")
        .single_line()
        .grow(1.0)
        .color(r.text.text.paint())
        .placeholder("me@host", r.text.faint.paint())
        .on_edit(|d: &mut Desk| &mut d.machines.field)
        .on_submit(|d: &mut Desk, _| d.add_typed_machine());
    let field = Field {
        fill: Some(r.layer.ground.paint()),
        touch: phone,
        enabled: true,
    };
    let input = field.shell(t).grow(1.0).child(field.fit(input, font, t));
    if phone && t.large_text() {
        // Keep the address readable at accessibility sizes instead of
        // giving it only the space left beside the setup action.
        return col()
            .key("machine-setup-form")
            .w_full()
            .gap(t.space.s2)
            .child(input.w_full())
            .child(setup_action(desk, t).w_full());
    }
    row()
        .w_full()
        .gap(t.space.s2)
        .items_center()
        .child(input)
        .child(setup_action(desk, t))
}

/// One line of progress or outcome under the field, in its tone.
fn outcome(words: String, tone: phux_design::Tone, t: &Tokens) -> El {
    crate::ui::status_line(tone, words, t)
}

/// A failed add's own words, folded until asked for, for support.
fn details(raw: &str, open: bool, t: &Tokens) -> El {
    let toggle = button(
        "machine-add-details",
        if open { "Hide details" } else { "Details" },
        ButtonVariant::GhostMuted,
        Size::SMALL,
        t,
    )
    .grow(0.0)
    .expanded(open)
    .on_press(|d: &mut Desk| d.machines.details_shown = !d.machines.details_shown);
    col()
        .w_full()
        .gap(t.space.s1)
        .child(toggle)
        .children(open.then(|| {
            text(raw.to_owned())
                .key("machine-add-details-text")
                .font(t.ty.mono_caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .selectable(true)
        }))
}

/// Keep an expanded phone palette with the host it changes. The boundary is
/// decorative: the row and its controls retain their own input and semantics.
fn host_group(name: Option<&str>, host: El, desk: &Desk, t: &Tokens) -> El {
    let here = name.unwrap_or(LOCAL);
    let group = col()
        .key(format!("machine-group-{here}"))
        .w_full()
        .min_w(0.0)
        .gap(t.space.s1)
        .child(host)
        .children(picker(here, desk, t))
        .children(checklist::checklist(name, desk, t));
    if desk.phone.is_some() && desk.machines.picking.as_deref() == Some(here) {
        group
            .radius(t.radius.sm)
            .border(t.space.hairline, t.roles.border.base.paint())
            .pb(t.space.s1)
    } else {
        group
    }
}

pub(super) fn sheet(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let s = &t.space;
    let list = &desk.machines;
    if !list.open {
        return None;
    }
    let mut body = col()
        .w_full()
        .gap(s.s1)
        .children(offer(desk, t))
        .child(host_group(None, local_machine(desk, t), desk, t));
    for host in &list.hosts {
        body = body.child(host_group(
            Some(&host.name),
            machine(host, desk, t),
            desk,
            t,
        ));
    }
    let phone = desk.phone.is_some();
    let head = |title| {
        col()
            .w_full()
            .pt(s.s3)
            .pb(s.s1)
            .child(heading(Level::Section, title, phone, t))
    };
    if !list.peers.is_empty() {
        body = body.child(head("On your tailnet"));
        for tailnet in &list.peers {
            body = body.child(self::peer(tailnet, desk.phone.is_some(), t));
        }
    }
    let config: Vec<_> = list.unregistered_ssh().collect();
    if !config.is_empty() {
        body = body.child(head("In your ssh config"));
        for alias in config {
            body = body.child(ssh_host(alias, desk, t));
        }
    }
    body = body.child(head("Add a host")).child(field(desk, t)).child(
        text("Uses your ssh access, and installs phux there if it's missing.")
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .wrap(),
    );
    if let Some(step) = &list.adding {
        body = body.child(outcome(step.clone(), phux_design::Tone::Working, t));
    }
    if let Some(error) = &list.error {
        body = body.child(outcome(error.clone(), phux_design::Tone::Failed, t));
    }
    match &list.outcome {
        Some(Ok(done)) => body = body.child(outcome(done.clone(), phux_design::Tone::Done, t)),
        Some(Err(why)) => {
            body = body
                .child(outcome(why.clone(), phux_design::Tone::Failed, t))
                .children(
                    list.details
                        .as_deref()
                        .map(|raw| details(raw, list.details_shown, t)),
                );
        }
        None => {}
    }
    // A phone's rests on the bottom edge, its field above the keyboard.
    let sheet = Sheet::new(
        "machines",
        "Hosts",
        SheetWidth::Compact,
        Desk::close_machines,
    )
    .bottom(Bottom::Machines)
    .hints(vec![("esc", "close")]);
    Some(sheet.build(desk, body, t))
}
