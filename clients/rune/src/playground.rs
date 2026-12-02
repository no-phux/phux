// style-literals: illustration (the galaxy's palette; its chrome draws
// from the tokens in `ui::playground`)
//! The harness colours the galaxy paints agents in.

pub(crate) type Rgb = [f32; 3];
pub(crate) type Pt = [f32; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Harness {
    Claude,
    Codex,
    OpenCode,
    Gemini,
    Other,
}

/// A harness's colours.
#[derive(Debug, PartialEq)]
pub(crate) struct Species {
    pub harness: Harness,
    pub body: Rgb,
    pub belly: Rgb,
    pub fin: Rgb,
}

pub(crate) const CLAUDE: Species = Species {
    harness: Harness::Claude,
    body: [255.0, 118.0, 58.0],
    belly: [255.0, 216.0, 176.0],
    fin: [255.0, 148.0, 84.0],
};
pub(crate) const CODEX: Species = Species {
    harness: Harness::Codex,
    body: [44.0, 102.0, 232.0],
    belly: [150.0, 202.0, 255.0],
    fin: [255.0, 212.0, 64.0],
};
pub(crate) const OPENCODE: Species = Species {
    harness: Harness::OpenCode,
    body: [242.0, 196.0, 50.0],
    belly: [255.0, 244.0, 186.0],
    fin: [248.0, 172.0, 36.0],
};
pub(crate) const GEMINI: Species = Species {
    harness: Harness::Gemini,
    body: [150.0, 98.0, 242.0],
    belly: [222.0, 204.0, 255.0],
    fin: [104.0, 222.0, 255.0],
};
pub(crate) const OTHER: Species = Species {
    harness: Harness::Other,
    body: [112.0, 190.0, 186.0],
    belly: [222.0, 246.0, 240.0],
    fin: [86.0, 170.0, 204.0],
};

/// Declared kind slug first, then the agent name, then the fallback colours.
pub(crate) fn species(kind: Option<&str>, name: &str) -> &'static Species {
    let of = |s: &str| {
        let s = s.to_ascii_lowercase();
        [
            ("claude", &CLAUDE),
            ("codex", &CODEX),
            ("opencode", &OPENCODE),
            ("gemini", &GEMINI),
        ]
        .into_iter()
        .find(|(slug, _)| s.starts_with(slug))
        .map(|(_, species)| species)
    };
    kind.and_then(of).or_else(|| of(name)).unwrap_or(&OTHER)
}

#[cfg(test)]
mod tests;
