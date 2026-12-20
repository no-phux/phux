//! The house voice a toast leads with: a brief headline over its words.

use super::{Notice, NoticeKind};

/// What a failure's toast leads with: a word in the house voice, the
/// detail under it. Picked by the words, so one failure keeps its line.
const PHUXED: &[&str] = &[
    "u phuxed up",
    "well, phux",
    "that's phuxed",
    "phux.",
    "oof",
    "nope",
    "phuxed it",
    "not today",
];

/// What a tip leads with.
const PSST: &[&str] = &["psst", "pro move", "heads up"];

/// What a long note leads with; a short one is its own headline.
const FYI: &[&str] = &["fyi", "heads up", "noted"];

/// Longest words that read as a headline alone, in characters.
const BRIEF: usize = 36;

/// A line from `lines` for `text`, the same one every frame (FNV-1a).
fn pick(lines: &'static [&'static str], text: &str) -> &'static str {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let at = usize::try_from(hash % lines.len() as u64).unwrap_or_default();
    lines[at]
}

impl Notice {
    /// What the toast leads with, brief: a failure's line in the house
    /// voice, a tip's nudge, or a short note's own words.
    pub fn headline(&self) -> &str {
        match self.kind {
            NoticeKind::Error => pick(PHUXED, &self.text),
            NoticeKind::Tip => pick(PSST, &self.text),
            NoticeKind::Info if self.detail().is_none() => &self.text,
            NoticeKind::Info => pick(FYI, &self.text),
        }
    }

    /// The words under the headline, when it isn't the words themselves.
    pub fn detail(&self) -> Option<&str> {
        let brief = self.kind == NoticeKind::Info && self.text.chars().count() <= BRIEF;
        (!brief).then_some(self.text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_leads_with_the_house_voice_and_keeps_its_line() {
        let notice = |kind, text: &str| Notice {
            kind,
            text: text.to_owned(),
            action: None,
            chord: None,
            target: None,
        };
        let failed = notice(NoticeKind::Error, "Couldn't reach the host.");
        assert!(PHUXED.contains(&failed.headline()));
        assert_eq!(failed.headline(), failed.clone().headline(), "stable");
        assert_eq!(failed.detail(), Some("Couldn't reach the host."));
        let brief = notice(NoticeKind::Info, "Copied");
        assert_eq!((brief.headline(), brief.detail()), ("Copied", None));
        let long = notice(NoticeKind::Info, "build: finished — 3 warnings, 0 errors");
        assert!(FYI.contains(&long.headline()));
        assert_eq!(long.detail(), Some(long.text.as_str()));
    }
}
