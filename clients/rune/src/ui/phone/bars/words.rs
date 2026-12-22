//! What the top bar says: where you are, and what is on its way.

use phux_design::State;

use super::native_machine;
use crate::desk::Desk;

/// What the bar says: its title, the line under it, and whether that
/// names a session.
pub(super) fn words(desk: &Desk) -> (String, Option<String>, bool) {
    if let Some(words) = standing_in(desk) {
        return words;
    }
    // The session of the pane drawn, not the one just chosen: both lines
    // change in the frame the terminal under them does.
    let session = (desk.shown_resource())
        .and_then(|id| desk.addressable_of(id))
        .map(|r| r.session)
        .or_else(|| desk.selected_session_name());
    // With no terminal on screen the title names the computer instead.
    let title = if desk.connection.shown.is_some() {
        asking(desk).unwrap_or_else(|| pane_title(desk))
    } else {
        desk.machines.label().to_owned()
    };
    // No session yet: no line about one, only whether the computer is
    // still being reached, or reached again under a stale terminal.
    let parts = session.as_ref().map_or_else(
        || reaching(desk).into_iter().map(str::to_owned).collect(),
        |session| place_detail(desk, session),
    );
    // A terminal can arrive before either its title or session. Use the
    // same two lines as before the first frame, rather than promoting
    // "Connecting… · computer" to one large, easily clipped title.
    let machine = match native_machine(desk) {
        Some(machine) if session.is_none() && title.trim().is_empty() => {
            return (machine.to_owned(), subtitle(machine, parts, None), false);
        }
        // Naming both the tab and the pane leaves no room for the
        // computer; it is back once the keyboard goes down.
        Some(_) if both_places(desk) => None,
        other => other,
    };
    let detail = subtitle(&title, parts, machine);
    (title, detail, session.is_some())
}

/// What the bar says of the link with no session to name: a terminal
/// offline is being reconnected, as `place_detail` says beside a session,
/// or plainly offline when it waits for a person.
fn reaching(desk: &Desk) -> Option<&'static str> {
    if desk.reconnecting() {
        Some("Reconnecting…")
    } else if desk.offline() {
        Some("Offline…")
    } else if desk.link_state() == State::Working {
        Some("Connecting…")
    } else {
        None
    }
}

/// While a switch stands in for the terminal on its way, the bar names
/// where it goes, as the stage does, not the terminal hidden under it:
/// that pane's name over its session, with no state or place of a pane
/// not there yet.
fn standing_in(desk: &Desk) -> Option<(String, Option<String>, bool)> {
    if !desk.switch_covers() {
        return None;
    }
    let session = desk.phone_current_session()?;
    let pane = (desk.connection.wanted.as_ref())
        .and_then(|(id, _)| desk.addressable_of(id))
        .map(|r| r.label)
        .filter(|label| !label.trim().is_empty());
    let (title, detail) = match pane {
        Some(pane) => (pane, session),
        None => (session, "Opening…".to_owned()),
    };
    let detail = subtitle(&title, vec![detail], native_machine(desk));
    Some((title, detail, true))
}

pub(super) fn subtitle(
    title: &str,
    mut parts: Vec<String>,
    machine: Option<&str>,
) -> Option<String> {
    if let Some(machine) = machine
        && !parts.iter().any(|part| part.trim() == machine.trim())
    {
        parts.push(machine.to_owned());
    }
    // Shell titles often include their project: “zsh · phux”. Don't
    // repeat that entire component below it, or drop a partial match.
    parts.retain(|part| {
        !part.trim().is_empty() && !title.split(" · ").any(|word| word.trim() == part.trim())
    });
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What the pane on screen asks now, while it asks: an agent's own title
/// names its first task and goes stale over a run of questions.
fn asking(desk: &Desk) -> Option<String> {
    let ask = desk.activities.ask(desk.shown_resource()?)?;
    let line = ask.text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.to_owned())
}

/// The shown pane's own name, in the frame it shows: the window title
/// only follows it a poll later, and names the pane's session after it.
pub(in crate::ui::phone) fn pane_title(desk: &Desk) -> String {
    let shown = desk.shown_resource();
    if let Some(pane) = shown.and_then(|id| desk.addressable_of(id)) {
        return pane.label;
    }
    let full = desk.window_title();
    shown
        .and_then(|id| desk.session_of_terminal(id))
        .and_then(|session| full.strip_suffix(&format!(" — {session}")))
        .unwrap_or(full)
        .to_owned()
}

fn place_detail(desk: &Desk, session: &str) -> Vec<String> {
    let state = desk
        .connection
        .shown
        .as_ref()
        .map(|shown| desk.activities.mark(&shown.resource).word());
    // Offline, its last state is stale: say what the app is doing instead.
    let state = if desk.reconnecting() {
        Some("reconnecting")
    } else if desk.offline() {
        Some("offline")
    } else {
        state
    };
    let mut parts = vec![session.to_owned()];
    if let Some(word) = state.filter(|word| !word.is_empty()) {
        parts.push(word.to_owned());
    }
    // "session 1 of 1" says nothing, and the line has no room to spare.
    if desk.settings.session_indicators
        && desk.ordered_sessions().len() > 1
        && let Some(position) = session_position(desk, session)
    {
        parts.push(position);
    }
    // With the strip tucked away the title says which tab this is; a
    // sideways swipe still pages between them.
    if let Some((at, of)) = tucked_tab(desk) {
        parts.push(format!("tab {at}/{of}"));
    }
    // A split tab shows one pane at a time: with its chips tucked away,
    // the title says which.
    if desk.phone_panes_tucked()
        && let Some((at, of)) = desk.phone_pane_place()
    {
        parts.push(format!("pane {at}/{of}"));
    }
    parts
}

/// Whether the line names both the tab and the pane: the on-screen
/// keyboard has tucked both strips away.
fn both_places(desk: &Desk) -> bool {
    tucked_tab(desk).is_some() && desk.phone_panes_tucked() && desk.phone_pane_place().is_some()
}

pub(super) fn session_position(desk: &Desk, session: &str) -> Option<String> {
    let sessions = desk.ordered_sessions();
    let at = sessions.iter().position(|s| s.name == session)?;
    Some(format!("session {}/{}", at + 1, sessions.len()))
}

/// The tab strip steps aside while a keyboard is up: typing wants the
/// rows, and a sideways swipe on the terminal pages tabs, naming where it
/// lands. The active tab's place, counted from one, when it has.
fn tucked_tab(desk: &Desk) -> Option<(usize, usize)> {
    let tabs = &desk.connection.tabs.list;
    if tabs.len() < 2 || !desk.phone_tabs_tucked() {
        return None;
    }
    let at = tabs.iter().position(|tab| tab.active)?;
    Some((at + 1, tabs.len()))
}
