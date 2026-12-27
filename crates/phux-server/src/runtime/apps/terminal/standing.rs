//! Standing mirrors (`[[mirrors]]`, `docs/resource-kinds.md#standing-mirrors`)
//! and producers (`[[producers]]`, `docs/resource-kinds.md#standing-producers`).
//!
//! One task keeps each entry's command running in a pane of its own
//! ephemeral session: an exited pane is replaced after a backoff, a hot
//! upgrade's carried pane is adopted, one whose binary was replaced since it
//! started is restarted, and a config reload closes removed entries and
//! restarts changed ones. It touches only panes it started: a person's
//! session that happens to have an entry's name, or their split beside a
//! producer, is left alone. On macOS the pane only holds the session and Rune
//! runs the mirror into it, so the TCC prompts are Rune's.

use std::collections::BTreeMap;

use phux_config::{MirrorConfigEntry, ProducerConfigEntry};

/// Every standing session to keep, by name, with the argv it runs, and why any
/// entry asks for none; a first word `phux` is this server's own binary.
pub(crate) fn units(
    mirrors: &[MirrorConfigEntry],
    producers: &[ProducerConfigEntry],
) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut skipped = Vec::new();
    let mirrors = mirrors.iter().map(|entry| {
        let mut argv = vec!["phux".to_owned()];
        argv.extend(entry.args());
        (entry.session_name(), argv)
    });
    let producers = producers
        .iter()
        .map(|entry| (entry.session_name(), entry.command.clone()));
    let mut wanted = BTreeMap::new();
    for (name, argv) in mirrors.chain(producers) {
        if argv.first().is_none_or(String::is_empty) {
            skipped.push(format!("{name}: the entry has no command"));
        } else if wanted.insert(name.clone(), argv).is_some() {
            skipped.push(format!(
                "{name}: two entries use this session; the last one runs"
            ));
        }
    }
    (wanted, skipped)
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
