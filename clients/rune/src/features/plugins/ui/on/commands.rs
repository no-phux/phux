//! Generation- and incarnation-qualified command identities for the confined VM.
use super::{COMMAND, LOG, OFF, admission, host, sheets};
use crate::desk::Desk;
use crate::palette::{Item, Target};
use rune::Tx;

pub(super) fn run(desk: &mut Desk, id: &str, tx: &mut Tx) -> bool {
    if let Some(identity) = id.strip_prefix(LOG) {
        return open_log(desk, identity);
    }
    if let Some(identity) = id.strip_prefix(OFF) {
        return turn_off(desk, identity);
    }
    let Some(identity) = id.strip_prefix(COMMAND) else {
        return false;
    };
    let Some((plugin, command)) = admission::command_target(desk, identity) else {
        return true;
    };
    run_script(desk, &plugin, &command, tx)
}

fn open_log(desk: &mut Desk, identity: &str) -> bool {
    if let Some((plugin, _)) = admission::command_target(desk, identity) {
        desk.features.plugin_ui.log = Some(plugin);
    }
    true
}

fn turn_off(desk: &mut Desk, identity: &str) -> bool {
    let Some((plugin, _)) = admission::command_target(desk, identity) else {
        return true;
    };
    let ui = &mut desk.features.plugin_ui;
    let name = ui
        .running
        .iter()
        .find(|r| r.found.id == plugin)
        .map(|r| r.found.name.clone());
    ui.turn_off(&plugin);
    if let Some(name) = name {
        desk.say(
            crate::desk::NoticeKind::Info,
            format!("Turned off {name} in the window."),
        );
    }
    true
}

fn run_script(desk: &mut Desk, plugin: &str, command: &str, tx: &mut Tx) -> bool {
    let Some(running) = desk
        .features
        .plugin_ui
        .running
        .iter()
        .find(|r| r.found.id == plugin && r.stopped().is_none())
    else {
        return true;
    };
    let run = running
        .reg
        .commands
        .borrow()
        .iter()
        .find(|c| c.id == command)
        .map(|c| c.run.clone());
    let Some(run) = run else { return true };
    let reg = running.reg.clone();
    if !admission::current(desk, &reg) {
        return true;
    }
    let (_, asked) = reg.during(true, || running.script.spawn_fn(&run, &[], Some(tx)));
    host::apply(desk, &reg, asked);
    true
}

pub(super) fn palette(desk: &Desk) -> Vec<Item> {
    if !super::wanted(desk) || !admission::catalog_current(desk) || !admission::source_current(desk)
    {
        return Vec::new();
    }
    let ui = &desk.features.plugin_ui;
    let commands = ui
        .running
        .iter()
        .filter(|r| r.stopped().is_none())
        .flat_map(|running| {
            running
                .reg
                .commands
                .borrow()
                .iter()
                .map(|command| Item {
                    title: command.title.clone(),
                    detail: running.found.name.clone(),
                    kind: "action",
                    target: Target::Feature(admission::palette_key(
                        desk,
                        COMMAND,
                        &running.found.id,
                        &command.id,
                    )),
                })
                .collect::<Vec<_>>()
        });
    let logs = ui.running.iter().map(|running| Item {
        title: sheets::log_title(&running.found.name),
        detail: running.found.id.clone(),
        kind: "action",
        target: Target::Feature(admission::palette_key(desk, LOG, &running.found.id, "")),
    });
    let off = ui.running.iter().map(|running| Item {
        title: format!("Turn Off {} in the Window", running.found.name),
        detail: running.found.id.clone(),
        kind: "action",
        target: Target::Feature(admission::palette_key(desk, OFF, &running.found.id, "")),
    });
    commands.chain(logs).chain(off).collect()
}
