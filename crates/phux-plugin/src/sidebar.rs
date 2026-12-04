//! Plugin `[[sidebar]]` sections, the half every client shares: which
//! declarations a strip keeps, how a row's `format` resolves for one pane,
//! how many sections fit, and how a section's reserved rows fill.
//!
//! A client supplies the per-pane facts (its tab labels, titles, working
//! directories, agents and exit codes) and draws the result; nothing here
//! runs a process or knows about a screen.

use phux_config::plugin::PluginManifest;

/// Most plugin sections one sidebar lays out; further declarations are
/// dropped with a warning when the specs are built.
pub const MAX_SECTIONS: usize = 4;

/// Body rows the client's own lists keep before any plugin section is laid
/// (a header and three rows each, for two lists).
pub const MIN_CORE_ROWS: usize = 8;

/// The longest a resolved row runs, in characters. Pane titles are written
/// by whatever runs in the pane, so a row is bounded before any client
/// draws it.
pub const MAX_ROW_CHARS: usize = 256;

/// The word a section with no resolving pane shows in its first row.
pub const EMPTY_WORD: &str = "none";

/// One declared section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionSpec {
    /// Header text.
    pub title: String,
    /// Row template with `{token}` placeholders (validated at manifest load).
    pub format: String,
    /// Rows reserved under the header.
    pub rows: u8,
}

/// Flatten enabled manifests into section specs, in manifest then
/// declaration order, keeping at most [`MAX_SECTIONS`].
#[must_use]
pub fn specs_from_manifests(manifests: &[PluginManifest]) -> Vec<SectionSpec> {
    let mut specs = Vec::new();
    for manifest in manifests {
        for section in &manifest.sidebar {
            if specs.len() == MAX_SECTIONS {
                tracing::warn!(
                    plugin = %manifest.id,
                    section = %section.id,
                    max = MAX_SECTIONS,
                    "plugin sidebar section past the strip's limit; skipping",
                );
                continue;
            }
            specs.push(SectionSpec {
                title: section.title.clone(),
                format: section.format.clone(),
                rows: section.rows,
            });
        }
    }
    specs
}

/// `format` with every `{token}` replaced by `token(name)`.
///
/// `None` when any token is missing or blank, or the whole row is. Values
/// are trimmed; control characters are dropped and the row is cut at
/// [`MAX_ROW_CHARS`], so no escape sequence reaches a screen.
#[must_use]
pub fn render_row(format: &str, token: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(format.len());
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        let value = token(&after[..close])?;
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        out.push_str(value);
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    let clean: String = out
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ROW_CHARS)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// How many leading sections, each a header plus its reserved rows, fit
/// `room` rows; the last declared yields first.
#[must_use]
pub fn fitting(reserved: impl IntoIterator<Item = u8>, room: usize) -> usize {
    let mut used = 0;
    let mut fit = 0;
    for rows in reserved {
        used += 1 + usize::from(rows);
        if used > room {
            break;
        }
        fit += 1;
    }
    fit
}

/// What one reserved row of a section shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The `n`th resolved row.
    Entry(usize),
    /// Nothing resolved: [`EMPTY_WORD`].
    Empty,
    /// More resolved than fit: this many are not shown (`+N more`).
    More(usize),
    /// Reserved, unfilled: the band keeps its height.
    Blank,
}

/// Exactly `reserved` slots for a section that resolved for `count` panes.
///
/// The entries, or [`Slot::Empty`], or the entries that fit with a last
/// [`Slot::More`]; the rest [`Slot::Blank`], so a section filling never
/// moves what is below it.
#[must_use]
pub fn slots(reserved: u8, count: usize) -> Vec<Slot> {
    let room = usize::from(reserved);
    let mut slots = Vec::with_capacity(room);
    if room == 0 {
        return slots;
    }
    if count == 0 {
        slots.push(Slot::Empty);
    } else if count > room {
        slots.extend((0..room - 1).map(Slot::Entry));
        slots.push(Slot::More(count - (room - 1)));
    } else {
        slots.extend((0..count).map(Slot::Entry));
    }
    slots.resize(room, Slot::Blank);
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(token: &str) -> Option<String> {
        match token {
            "window" => Some("build".to_owned()),
            "title" => Some("  cargo  ".to_owned()),
            "cwd" => Some(String::new()),
            "index" => Some("1".to_owned()),
            "evil" => Some("a\u{1b}[31mb\u{7}".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn a_row_resolves_only_when_every_token_does() {
        assert_eq!(
            render_row("{index}:{window} {title}", facts).as_deref(),
            Some("1:build cargo")
        );
        assert_eq!(render_row("{window} exit {exit}", facts), None);
        assert_eq!(render_row("in {cwd}", facts), None, "a blank value");
        assert_eq!(render_row("   ", facts), None);
        assert_eq!(
            render_row("open { brace", facts).as_deref(),
            Some("open { brace")
        );
    }

    #[test]
    fn a_row_carries_no_control_characters_and_is_bounded() {
        assert_eq!(render_row("{evil}", facts).as_deref(), Some("a[31mb"));
        let long = "x".repeat(MAX_ROW_CHARS * 2);
        let row = render_row(&long, facts).expect("a row");
        assert_eq!(row.chars().count(), MAX_ROW_CHARS);
    }

    #[test]
    fn whole_sections_fit_or_none_does() {
        let sections = [3u8; 6];
        assert_eq!(fitting(sections, 0), 0);
        assert_eq!(fitting(sections, 3), 0);
        assert_eq!(fitting(sections, 4), 1);
        assert_eq!(fitting(sections, 11), 2);
        assert_eq!(fitting(sections, 100), 6);
    }

    #[test]
    fn slots_hold_the_reserved_height_whatever_the_population() {
        use Slot::{Blank, Empty, Entry, More};
        assert_eq!(slots(3, 0), [Empty, Blank, Blank]);
        assert_eq!(slots(3, 2), [Entry(0), Entry(1), Blank]);
        assert_eq!(slots(3, 3), [Entry(0), Entry(1), Entry(2)]);
        assert_eq!(slots(3, 9), [Entry(0), Entry(1), More(7)]);
        assert_eq!(slots(1, 4), [More(4)]);
        assert!(slots(0, 4).is_empty());
    }

    #[test]
    fn specs_keep_declaration_order_and_cap_the_count() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux-plugin.toml");
        let mut body = String::from(
            "id = \"com.example.s\"\nname = \"S\"\nversion = \"0.1.0\"\nmin_phux_version = \"0.0.2\"\n",
        );
        for i in 0..6 {
            use std::fmt::Write as _;
            let _ = write!(
                body,
                "[[sidebar]]\nid = \"s{i}\"\ntitle = \"Section {i}\"\nformat = \"{{title}}\"\n"
            );
        }
        std::fs::write(&path, body).expect("write");
        let manifest = phux_config::plugin::load_plugin_manifest(&path).expect("load");
        let specs = specs_from_manifests(std::slice::from_ref(&manifest));
        assert_eq!(specs.len(), MAX_SECTIONS);
        assert_eq!(specs[0].title, "Section 0");
        assert_eq!(
            specs[0].rows,
            phux_config::plugin::SIDEBAR_SECTION_DEFAULT_ROWS
        );
    }
}
