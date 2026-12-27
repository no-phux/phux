//! The reader receipt (`rune-reader.json`, QualificationReader.swift): what
//! `VoiceOver` meets over Rune's drawing on the Sessions page, the terminal a
//! row's accessibility activation opened, and the Inbox.

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use serde_json::Value;

use super::reports::SESSION;

pub(crate) const READER_SIGNAL: &str = "sh.phux.rune.qualification.reader";
const ROW: &str = "phone-session-pane-";
/// Over protocol 2: a block, under its session's own line.
const ROW_TWO: &str = "phone-two-block-row-";
const HEAD_TWO: &str = "phone-two-session-head-";
const SESSIONS: &str = "phone-navigation-layer-modal";
const INBOX: &str = "inbox-scrim";

/// One stop: Rune's element, or a `UIKit` control in its place.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stop {
    Native {
        native: String,
    },
    Rune {
        key: String,
        role: String,
        label: String,
        frame: [f64; 4],
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reader {
    schema: u64,
    sessions: Vec<Stop>,
    activated: String,
    terminal: Vec<Stop>,
    inbox: Vec<Stop>,
    screens: Vec<String>,
}

fn rune(stops: &[Stop]) -> impl Iterator<Item = (&str, &str, &str)> {
    stops.iter().filter_map(|stop| match stop {
        Stop::Rune {
            key, role, label, ..
        } => Some((key.as_str(), role.as_str(), label.as_str())),
        Stop::Native { .. } => None,
    })
}

/// Every stop is named and at least a point square; a `UIKit` control names
/// its Rune key.
fn usable(stops: &[Stop], page: &str) -> Result<()> {
    ensure!(!stops.is_empty(), "the reader met nothing on {page}");
    for stop in stops {
        let fine = match stop {
            Stop::Native { native } => !native.is_empty(),
            Stop::Rune { label, frame, .. } => {
                !label.trim().is_empty() && frame[2] >= 1.0 && frame[3] >= 1.0
            }
        };
        ensure!(fine, "an unnamed or empty reader stop on {page}");
    }
    Ok(())
}

/// Sessions read its rows, one of them this qualification's session; that
/// row's activation showed the terminal, read as one live element; the
/// Inbox read as its own screen, under its heading.
pub(crate) fn validate_reader(value: &Value, line_two: bool) -> Result<()> {
    let reader = Reader::deserialize(value).context("invalid reader qualification")?;
    ensure!(reader.schema == 1, "invalid reader qualification");
    usable(&reader.sessions, "Sessions")?;
    usable(&reader.terminal, "the terminal")?;
    usable(&reader.inbox, "the Inbox")?;
    let (kind, named) = if line_two {
        (ROW_TWO, HEAD_TWO)
    } else {
        (ROW, ROW)
    };
    let row =
        |(key, _, label): &(&str, &str, &str)| key.starts_with(named) && label.contains(SESSION);
    ensure!(
        rune(&reader.sessions).any(|stop| row(&stop)),
        "the reader met no row for {SESSION} on Sessions"
    );
    let activated = rune(&reader.sessions).any(|(key, ..)| key == reader.activated);
    ensure!(
        reader.activated.starts_with(kind) && activated,
        "the reader activated no Sessions row"
    );
    let terminal = rune(&reader.terminal).any(|(_, role, _)| role == "terminal");
    let covered = rune(&reader.terminal).any(|(key, ..)| key.starts_with(kind));
    ensure!(
        terminal && !covered,
        "activating a row did not show the terminal to the reader"
    );
    let heading = rune(&reader.inbox).any(|(_, role, label)| role == "heading" && label == "Inbox");
    let screen =
        reader.screens.iter().any(|s| s == INBOX) && !reader.screens.iter().any(|s| s == SESSIONS);
    ensure!(heading && screen, "the reader did not meet the Inbox");
    Ok(())
}
