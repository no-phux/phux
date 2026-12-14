//! What the window draws for plugin UI: each section under a heading the
//! window draws with the plugin's name (so a plugin can't pass its rows off
//! as the window's own list), status items in a clipped slot, a card when a
//! plugin failed, and the prompt that turns a plugin on.
//!
//! The prompt is the window's own chrome and never holds plugin content. It
//! denies by default: Escape, the scrim and "Not now" decline; only a press
//! on "Turn on" or ⌘↩ (Ctrl+Return off the Mac) allows, and a plain Return
//! or Space on a focused button does nothing.

use phux_client_core::pane_label::home_path;
use phux_design::Mode;
use rune::{El, Key, KeyEvent, Tx, col, row, text};
use rune_kit::ButtonVariant;

use super::Running;
use super::trust::{BASELINE, asks, capability_words};
use crate::desk::Desk;
use crate::ui::tokens::SheetWidth;
use crate::ui::tokens::layout::{PLUGIN_UI, TITLEBAR};
use crate::ui::{Paint, Sheet, SidebarHeading, Size, Tokens, button};

/// The sidebar's band holds at most this many sections, `[[sidebar]]`
/// sections and plugin UI sections together.
pub(crate) const MAX_BAND: usize = 4;
/// Tallest one plugin section draws; more is clipped.
pub(crate) const SECTION_MAX_H: f32 = PLUGIN_UI.section;
/// Tallest a status item draws: the title bar's controls' height.
pub(crate) const STATUS_MAX_H: f32 = PLUGIN_UI.status;

/// Copy the window's colours, under the names `@rune/ui` props use, into
/// each VM, so a plugin's `"text-secondary"` is this theme's.
pub(super) fn ink(running: &Running, t: &Tokens) {
    let r = &t.roles;
    let ink = vec![
        ("bg", r.layer.sidebar.paint()),
        ("card", r.layer.raised.paint()),
        ("card-border", r.border.muted.paint()),
        ("text", r.text.text.paint()),
        ("text-secondary", r.text.dim.paint()),
        ("faint", r.text.faint.paint()),
        ("separator", r.border.muted.paint()),
        ("hover", r.wash.hover.paint()),
        ("press", r.wash.press.paint()),
        ("selected", r.wash.selected.paint()),
        ("control-off", r.wash.selected.paint()),
        ("control-track", r.border.control.paint()),
        ("indicator", r.accent.accent.paint()),
        ("accent", r.accent.accent.paint()),
        ("needs-you", r.status.needs_you.paint()),
        ("working", r.status.working.paint()),
        ("failed", r.status.failed.paint()),
    ];
    *running.reg.ink.borrow_mut() = ink;
}

/// The memo version a render redoes on: the VM's, the facts' and the
/// theme's. A reloaded VM counts afresh, so its own id goes in too: its
/// first render must not reuse one holding the old VM's handlers.
pub(super) fn version(running: &Running, t: &Tokens) -> u64 {
    let vm = running.script.vm_id().unwrap_or_default().rotate_left(41);
    running.script.version() ^ (running.reg.facts.get() << 32) ^ t.version.rotate_left(17) ^ vm
}

fn dark(t: &Tokens) -> bool {
    t.roles.mode == Mode::Dark
}

/// What a plugin's `render` draws, memoized as `id` on `version`: nothing
/// for `null`, Rune's error card when it throws.
pub(super) fn render(
    running: &Running,
    id: &str,
    version: u64,
    t: &Tokens,
    f: &rune_psychoscript::JsFn,
) -> El {
    let dark = dark(t);
    match running.script.render_fn::<Desk>(id, version, dark, f, &[]) {
        Ok(body) => body.unwrap_or_else(rune::el),
        Err(err) => running.script.error_card::<Desk>(&err, dark),
    }
}

/// A heading the window draws: the section's title, and the plugin's name
/// after it in faint ink.
fn heading(key: String, title: &str, plugin: &str, t: &Tokens) -> El {
    SidebarHeading::Group
        .shell(key, t)
        .role("heading")
        .label(format!("{title}, from {plugin}"))
        .child(
            SidebarHeading::Group
                .title(title.to_owned(), t)
                .a11y_hidden(),
        )
        .child(
            text(plugin.to_owned())
                .font(t.ty.caption)
                .color(t.roles.text.faint.paint())
                .truncate()
                .a11y_hidden(),
        )
}

/// A plugin that stopped or never loaded: its name, why, and a press to
/// read its scripts again.
fn card(key: &str, name: &str, why: &str, reload: Option<String>, t: &Tokens) -> El {
    let first = why.lines().next().unwrap_or(why).to_owned();
    col()
        .key(format!("plugin-ui-{key}-error"))
        .w_full()
        .gap(t.space.s1)
        .px(t.space.s3)
        .py(t.space.s2)
        .radius(t.radius.md)
        .fill(t.roles.layer.raised.paint())
        .role("group")
        .label(format!("{name} stopped"))
        .child(heading(
            format!("plugin-ui-{key}-error-heading"),
            "Stopped",
            name,
            t,
        ))
        .child(crate::ui::error_line(first, t.ty.caption, t).selectable(true))
        .children(reload.map(|id| {
            button(
                format!("plugin-ui-{key}-reload"),
                "Reload",
                ButtonVariant::Outline,
                Size::SMALL,
                t,
            )
            .self_start()
            .on_press(move |desk: &mut Desk| reload_plugin(desk, &id))
        }))
}

/// Start a stopped plugin again in a fresh VM: a stopped one can't save
/// its hot state.
fn reload_plugin(desk: &mut Desk, id: &str) {
    desk.features.plugin_ui.restart(id);
}

/// Each running plugin's sections, within what the band has left after
/// the `[[sidebar]]` sections; a stopped plugin's card in their place.
pub(super) fn sidebar(desk: &Desk, t: &Tokens) -> Option<El> {
    let ui = &desk.features.plugin_ui;
    if desk.phone.is_some() {
        return None;
    }
    let mut room = MAX_BAND.saturating_sub(desk.plugins.surfaces.sections.len());
    let mut children = Vec::new();
    for running in &ui.running {
        let id = &running.found.id;
        if let Some(why) = running.stopped() {
            children.push(card(id, &running.found.name, &why, Some(id.clone()), t));
            continue;
        }
        ink(running, t);
        let version = version(running, t);
        for section in running.reg.sections.borrow().iter() {
            if room == 0 {
                break;
            }
            room -= 1;
            let key = format!("plugin-ui-{id}-{}", section.id);
            let body = render(running, &section.id, version, t, &section.render);
            children.push(
                col()
                    .key(key.clone())
                    .w_full()
                    .role("group")
                    .label(section.title.clone())
                    .child(heading(
                        format!("{key}-heading"),
                        &section.title,
                        &running.found.name,
                        t,
                    ))
                    .child(
                        col()
                            .key(format!("{key}-body"))
                            .w_full()
                            .max_h(SECTION_MAX_H)
                            .clip_rounded(0.0)
                            .child(body),
                    ),
            );
        }
    }
    for (found, why) in &ui.failed {
        children.push(card(&found.id, &found.name, why, None, t));
    }
    (!children.is_empty()).then(|| {
        col()
            .key("plugin-ui-sections")
            .w_full()
            .gap(t.space.s2)
            .px(t.space.s2)
            .children(children)
    })
}

/// Each running plugin's status items, each clipped to the title bar's
/// control height and a widget's width.
pub(super) fn status(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.phone.is_some() {
        return None;
    }
    let ui = &desk.features.plugin_ui;
    let mut items = Vec::new();
    for running in ui.running.iter().filter(|r| r.stopped().is_none()) {
        ink(running, t);
        let version = version(running, t);
        for item in running.reg.statuses.borrow().iter() {
            let id = format!("status:{}", item.id);
            let body = render(running, &id, version, t, &item.render);
            items.push(
                row()
                    .key(format!("plugin-ui-status-{}-{}", running.found.id, item.id))
                    .max_h(STATUS_MAX_H)
                    .max_w(TITLEBAR.widget_max)
                    .min_w(0.0)
                    .items_center()
                    .clip_rounded(0.0)
                    .help(running.found.name.clone())
                    .child(body),
            );
        }
    }
    (!items.is_empty()).then(|| {
        row()
            .key("plugin-ui-status")
            .gap(t.space.s3)
            .pr(t.space.s2)
            .min_w(0.0)
            .items_center()
            .children(items)
    })
}

/// The prompt's body lines, as the person reads them.
pub(crate) fn prompt_words(asking: &super::Asking) -> Vec<String> {
    let found = &asking.found;
    let mut words = vec![
        format!("{} {}", found.name, found.version),
        home_path(&found.root.to_string_lossy()),
        BASELINE.to_owned(),
        asks(&found.ui.capabilities).to_owned(),
    ];
    words.extend(
        (found.ui.capabilities.iter()).map(|capability| capability_words(capability).to_owned()),
    );
    words
}

/// Turn on the first plugin asking, or decline it.
pub(super) fn prompt(desk: &Desk, t: &Tokens) -> Option<El> {
    let asking = desk.features.plugin_ui.asking.first()?;
    let words = prompt_words(asking);
    let line = |key: &str, words: &str, ink: rune::Color| {
        text(words.to_owned())
            .key(format!("plugin-ui-prompt-{key}"))
            .font(t.ty.body)
            .color(ink)
            .wrap()
    };
    let (text_ink, dim) = (t.roles.text.text.paint(), t.roles.text.dim.paint());
    let mut body = col()
        .w_full()
        .gap(t.space.s2)
        .child(
            text(words[0].clone())
                .key("plugin-ui-prompt-name")
                .font(t.ty.lead)
                .color(text_ink)
                .wrap(),
        )
        .child(
            text(words[1].clone())
                .key("plugin-ui-prompt-folder")
                .font(t.ty.mono_caption)
                .color(dim)
                .truncate_middle()
                .help(words[1].clone()),
        )
        .child(line("baseline", &words[2], text_ink))
        .child(line("asks", &words[3], text_ink));
    for (at, capability) in words[4..].iter().enumerate() {
        body = body.child(line(
            &format!("capability-{at}"),
            &format!("• {capability}"),
            text_ink,
        ));
    }
    let not_now = button(
        "plugin-ui-not-now",
        "Not now",
        ButtonVariant::Outline,
        Size::LARGE,
        t,
    )
    .on_press(|desk: &mut Desk| desk.features.plugin_ui.not_now());
    let allow = button(
        "plugin-ui-allow",
        "Turn on",
        ButtonVariant::Submit,
        Size::LARGE,
        t,
    )
    .on_press(|desk: &mut Desk| desk.features.plugin_ui.allow());
    let foot = row()
        .gap(t.space.s2)
        .items_center()
        .on_key_preview(guard_allow)
        .child(not_now)
        .child(allow);
    let sheet = Sheet::new(
        "plugin-ui-prompt",
        "Turn on a plugin in the window?",
        SheetWidth::Compact,
        not_now_close,
    )
    .hints(vec![("Esc", "Not now"), (ALLOW_CHORD, "Turn on")])
    .foot(foot);
    Some(sheet.build(desk, body, t))
}

#[cfg(target_os = "macos")]
const ALLOW_CHORD: &str = "⌘↩";
#[cfg(not(target_os = "macos"))]
const ALLOW_CHORD: &str = "Ctrl+↩";

fn not_now_close(desk: &mut Desk) {
    desk.features.plugin_ui.not_now();
}

/// ⌘ on a Mac, Ctrl elsewhere, with Return and without a repeat.
fn allow_chord(event: &KeyEvent, tx: &Tx) -> bool {
    let m = event.mods;
    let held = if cfg!(target_os = "macos") {
        m.cmd
    } else {
        m.ctrl
    };
    matches!(event.key, Key::Enter) && held && !m.alt && !tx.key_repeat()
}

/// A plain Return or Space on a focused prompt button is swallowed: the
/// prompt is answered by a press or a chord, never a stray key.
fn guard_allow(_: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
    let activates =
        matches!(event.key, Key::Enter) || matches!(&event.key, Key::Text(t) if t == " ");
    activates && !allow_chord(event, tx)
}

/// A key while the prompt has the keyboard.
pub(super) fn prompt_key(desk: &mut Desk, event: &KeyEvent, tx: &Tx) {
    if allow_chord(event, tx) {
        desk.features.plugin_ui.allow();
    } else if matches!(event.key, Key::Escape) {
        desk.features.plugin_ui.not_now();
    }
}
