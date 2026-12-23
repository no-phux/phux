//! What a person should know about a conversion.

use std::fmt;
use std::path::PathBuf;

use phux_core::Org;
use phux_core::block::Rows;
use serde::Serialize;

use super::names::Shown;

mod note;

pub use note::{Note, Part};

/// What became of the 1.x records.
///
/// Its text is for a person and names things as they know them. Its JSON has
/// the keys too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Where the records came from.
    pub from: String,
    /// Where the 1.x files are.
    pub files: PathBuf,
    /// What there was.
    pub before: Counts,
    /// What there is.
    pub after: Counts,
    /// Every record that is not simply what it was.
    pub notes: Vec<Note>,
    /// Tabs whose whole name is digits. An old phux may have written them.
    pub numbered_tabs: usize,
    /// Panes that were opened from another. 2.0 keeps such a link only where
    /// one ends with the other.
    pub opened_from: usize,
    /// Blocks opened for somebody else by whoever is named. 1.x kept no more
    /// than that, and 2.0 says it is not known.
    pub on_behalf: usize,
    /// Sessions that knew which of their panes was used last.
    pub last_used: usize,
    /// Requests that are remembered as done, without their answers.
    pub requests: usize,
    /// What a phux host has besides, and this did not look at. Here so that
    /// a report without a note is not read as all being well.
    pub not_here: NotHere,
}

/// What is not converted here, each with what becomes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct NotHere(&'static [&'static str]);

impl Default for NotHere {
    fn default() -> Self {
        Self(&[
            "mail, claims, missions and decisions (the work store)",
            "what each device and key may do (grants, tokens and tickets)",
            "saved scrollback",
            "the autosave file and other archives of sessions",
            "sizes that a device had locked",
        ])
    }
}

/// How many of each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Sessions.
    pub sessions: usize,
    /// Tabs.
    pub tabs: usize,
    /// Blocks of this host: 1.x resources.
    pub blocks: usize,
    /// Those of them that are in no tab.
    pub in_no_tab: usize,
    /// Spots that show something on another host.
    pub remote: usize,
}

impl Counts {
    pub(super) fn of(org: &Org) -> Self {
        let layouts = org.arrangements();
        let groups: Vec<_> = layouts.flat_map(|layout| &layout.groups).collect();
        let slots = groups.iter().flat_map(|group| group.tree.leaves());
        let entries = slots.flat_map(phux_core::EntryRef::slot_entries);
        let (here, remote): (Vec<_>, Vec<_>) = entries
            .map(phux_core::EntryRef::resource)
            .partition(Option::is_some);
        let placed: std::collections::BTreeSet<_> = here.into_iter().flatten().collect();
        let blocks = org.resources().count();
        Self {
            sessions: org.sessions().count(),
            tabs: groups.len(),
            blocks,
            in_no_tab: blocks - placed.len(),
            remote: remote.len(),
        }
    }

    pub(super) fn after(rows: &Rows) -> Self {
        let here = rows.blocks.iter().filter(|b| super::convert::is_here(b));
        let blocks = here.clone().count();
        Self {
            sessions: rows.sessions.len(),
            tabs: rows.tabs.len(),
            blocks,
            in_no_tab: here.filter(|block| block.detached.is_some()).count(),
            remote: rows.blocks.len() - blocks,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Converted from {}.", Shown(&self.from))?;
        // Whole, or nobody can go there.
        let files = self.files.display().to_string();
        writeln!(
            f,
            "Nothing in your 1.x files was changed. They are in {files:?}."
        )?;
        writeln!(f, "Every @number below is the one it has now.\n")?;
        self.write_table(f, "now")?;
        if !self.needs_a_look() {
            writeln!(
                f,
                "\nAll that was converted here came over fine. There is nothing you have to do \
                 about it."
            )?;
        }
        self.write_notes(f)?;
        writeln!(f, "\nNot converted here, and not checked")?;
        let mut rest = self.not_here.0.iter();
        rest.try_for_each(|what| writeln!(f, "- {what}"))
    }
}

impl Report {
    /// Whether a person has to look at something.
    #[must_use]
    pub fn needs_a_look(&self) -> bool {
        self.notes.iter().any(|note| note.part() == Part::Look)
    }

    /// How many there were and are, the latter under `after`.
    pub(super) fn write_table(&self, f: &mut fmt::Formatter<'_>, after: &str) -> fmt::Result {
        let (was, is) = (self.before, self.after);
        writeln!(f, "{:18}{:>7}{after:>7}", "", "before")?;
        for (what, was, is) in [
            ("sessions", was.sessions, is.sessions),
            ("tabs", was.tabs, is.tabs),
            ("blocks here", was.blocks, is.blocks),
            ("  in no tab", was.in_no_tab, is.in_no_tab),
            ("on other hosts", was.remote, is.remote),
        ] {
            writeln!(f, "{what:18}{was:>7}{is:>7}")?;
        }
        Ok(())
    }

    /// Everything that is not simply what it was.
    pub(super) fn write_notes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (part, title) in Part::ALL {
            let mut notes = self.notes.iter().filter(|note| note.part() == part);
            if let Some(first) = notes.next() {
                writeln!(f, "\n{title}\n- {first}.")?;
                notes.try_for_each(|note| writeln!(f, "- {note}."))?;
            }
        }
        self.write_counts(f)
    }

    fn write_counts(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counts = [
            (
                self.numbered_tabs,
                "tab",
                "named only by a number, perhaps by an old phux",
            ),
            (
                self.opened_from,
                "pane",
                "without the note from which other pane it was opened",
            ),
            (
                self.on_behalf,
                "pane",
                "without the note for whom it was opened",
            ),
            (
                self.last_used,
                "session",
                "without the note which pane was used last",
            ),
            (
                self.requests,
                "earlier request",
                "remembered as done, so none is carried out twice",
            ),
        ];
        let mut counts = counts.iter().filter(|(count, ..)| *count > 0).peekable();
        if counts.peek().is_some() {
            writeln!(f, "\nAlso")?;
        }
        counts.try_for_each(|(count, of, what)| {
            let plural = if *count == 1 { "" } else { "s" };
            writeln!(f, "- {count} {of}{plural} {what}.")
        })
    }
}
