//! The machines sheet, and the sidebar control that opens it.
//!
//! Machine rows are OWN rows on tokens (kit `List` is label-only);
//! their actions are kit buttons; the colour swatches are a radio group.

use super::tokens::layout::MACHINES as GEOMETRY;
use crate::ui::tokens::Voice;
use rune::{Color, El, col, el, row, text, text_input};
use rune_kit::ButtonVariant;

use super::tokens::{Paint, SheetWidth, Tokens};
use super::{Field, Level, Sheet, Size, button, grown, heading, pressable};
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

pub fn switch(desk: &Desk, p: &Tokens) -> El {
    let t = p;
    let s = &t.space;
    pressable("machine-switch", t)
        .min_h(s.pointer_min)
        .px(s.s1)
        .gap(s.s2)
        .radius(t.radius.sm)
        .min_w(0.0)
        .items_center()
        .focusable(true)
        .label(format!("Machine: {}", desk.machines.label()))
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
        .help("Choose a machine")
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
/// when the link is gone.
fn current_state(desk: &Desk, t: &Tokens) -> Vec<El> {
    let word = desk.link_word();
    let up = word == "connected";
    if up {
        let color = host_color::on(desk.machines.label(), t.roles.layer.raised.paint());
        return vec![text(word).font(t.ty.caption).color(color)];
    }
    vec![
        super::badge::tone_badge(t, phux_design::State::Lost, Some(word.to_owned())),
        chip(
            "Retry",
            "machine-retry".to_owned(),
            desk.phone.is_some(),
            t,
            Desk::reconnect,
        ),
    ]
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
        .pl(GEOMETRY.nested)
        .pb(s.s1)
        .gap(s.icon_gap)
        .items_center()
        .flex_wrap()
        .role("radiogroup")
        .label(format!("Colour for {name}"));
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

/// An OWN row: `row_h` tall at least, `radius.sm`, the hover and
/// press washes, focusable; `current` is the window's own machine, drawn
/// with the selected treatment.
fn row_shell(key: String, current: bool, phone: bool, t: &Tokens) -> El {
    let s = &t.space;
    let shell = pressable(key, t)
        .w_full()
        .min_h(row_h(phone, t))
        .px(s.row_inset_x)
        .py(s.s1)
        .gap(s.s2)
        .radius(t.radius.sm)
        .items_center()
        .focusable(true)
        .focus_selected(current);
    // Recovery and management actions need another line on a narrow phone,
    // not a smaller label or a target clipped beyond the sheet.
    let shell = if phone { shell.flex_wrap() } else { shell };
    if current {
        super::lifted(shell, t)
    } else {
        shell
    }
}

/// A row's least height: a phone's rows are touch rows.
fn row_h(phone: bool, t: &Tokens) -> f32 {
    if phone {
        t.space.row_h_touch
    } else {
        t.space.row_h
    }
}

fn name(words: String, t: &Tokens) -> El {
    let font = t.ty.label.host(&words);
    text(words)
        .font(font)
        .color(t.roles.text.text.paint())
        .truncate()
        .min_w(0.0)
        .shrink()
}

fn local_machine(desk: &Desk, t: &Tokens) -> El {
    let current = desk.machines.current.is_none();
    let phone = desk.phone.is_some();
    row_shell(format!("machine-{LOCAL}"), current, phone, t)
        .label(LOCAL)
        .on_press(|d: &mut Desk| d.switch_machine(None))
        .child(color_button(LOCAL, phone, t))
        .child(name(LOCAL.to_owned(), t))
        .child(el().grow(1.0))
        .child(works(None, phone, t))
        .children(
            current
                .then(|| current_state(desk, t))
                .into_iter()
                .flatten(),
        )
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
    let shell =
        row_shell(format!("machine-{host_name}"), current, phone, t).label(host_name.clone());
    // A paused machine is not dialed, so its row opens nothing.
    let shell = if paused {
        shell
    } else {
        shell.on_press(move |d: &mut Desk| d.switch_machine(Some(held.clone())))
    };
    shell
        .child(color_button(&host_name, phone, t))
        .child(name(host_name.clone(), t))
        .child(el().grow(1.0))
        .children(host.ssh_only.then(|| detail("over ssh")))
        .children(paused.then(|| detail("paused")))
        .children(
            (current || !paused && !host.ssh_only)
                .then(|| works(Some(host_name.clone()), phone, t)),
        )
        .child(chip(
            if paused { "Resume" } else { "Pause" },
            format!("machine-pause-{host_name}"),
            phone,
            t,
            move |d: &mut Desk| d.pause_machine(pausing.clone(), !paused),
        ))
        .children(
            current
                .then(|| current_state(desk, t))
                .into_iter()
                .flatten(),
        )
        .children(removal(&host_name, desk, t))
}

fn peer(peer: &Peer, phone: bool, t: &Tokens) -> El {
    let s = &t.space;
    let held = peer.clone();
    let key = format!("peer-{}", peer.name);
    let shell = if peer.online {
        row_shell(key, false, phone, t)
            .label(peer.name.clone())
            .on_press(move |d: &mut Desk| d.add_peer(&held))
    } else {
        // Offline, it has nothing to press: the disabled row.
        row()
            .key(key)
            .w_full()
            .min_h(row_h(phone, t))
            .px(s.row_inset_x)
            .py(s.s1)
            .gap(s.s2)
            .items_center()
            .disabled(true)
    };
    let (word, ink) = if peer.online {
        ("Set up", t.roles.accent.accent_text)
    } else {
        ("offline", t.roles.text.faint)
    };
    shell
        .child(name(peer.name.clone(), t))
        .child(el().grow(1.0))
        .child(text(word).font(t.ty.caption).color(ink.paint()))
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
    row_shell(format!("ssh-host-{alias}"), false, desk.phone.is_some(), t)
        .label(alias.to_owned())
        .on_press(move |d: &mut Desk| d.add_ssh_host(&held))
        .child(name(alias.to_owned(), t))
        .child(el().grow(1.0))
        .child(word)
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
    row()
        .w_full()
        .gap(t.space.s2)
        .items_center()
        .child(field.shell(t).grow(1.0).child(field.fit(input, font, t)))
        .child(
            button(
                "machine-add",
                "Set up",
                ButtonVariant::Submit,
                Size::LARGE.touch(phone),
                t,
            )
            .on_press(|d: &mut Desk| d.add_typed_machine()),
        )
}

/// One line of progress or outcome under the field, in its tone.
fn outcome(words: String, tone: phux_design::Tone, t: &Tokens) -> El {
    text(words)
        .font(t.ty.caption)
        .color(t.status.tone(tone).ink)
        .wrap()
}

pub fn sheet(desk: &Desk, p: &Tokens) -> Option<El> {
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
        .child(local_machine(desk, t))
        .children(picker(LOCAL, desk, t))
        .children(checklist::checklist(None, desk, t));
    for host in &list.hosts {
        body = body
            .child(machine(host, desk, t))
            .children(picker(&host.name, desk, t))
            .children(checklist::checklist(Some(&host.name), desk, t));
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
    body = body
        .child(head("Add a machine"))
        .child(field(desk, t))
        .child(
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
        Some(Err(why)) => body = body.child(outcome(why.clone(), phux_design::Tone::Failed, t)),
        None => {}
    }
    // A phone's rests on the bottom edge, its field above the keyboard.
    let sheet = Sheet::new(
        "machines",
        "Machines",
        SheetWidth::Compact,
        Desk::close_machines,
    )
    .bottom(Bottom::Machines)
    .hints(vec![("esc", "close")]);
    Some(sheet.build(desk, body, t))
}
