//! The literal forms the ratchet finds, as small hand-written matchers.
//!
//! Each form counts its non-overlapping occurrences left to right, the way a
//! regular-expression `findall` would; a whole-line `//` comment (where
//! examples and citations live) is blanked first, keeping offsets.

/// A form of raw style literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Radius,
    Blur,
    Opacity,
    Spring,
    Scale,
    /// Padding (`.px(8.0)`): a control's inset, kept on tokens even in
    /// illustration art.
    Padding,
    Space,
    Type,
    TypeStruct,
    Border,
    Hex,
    ColorStruct,
    /// A local style constant with a literal value: `const R: f32 = 7.0;`
    /// then `.radius(R)`. A constant naming a token (`= SPACE.s3`) is fine.
    Const,
    /// A colour rebuilt by struct update (`Color { a: x, ..c }`) skips
    /// `Tokens::alpha`.
    ColorUpdate,
    /// A type role rebuilt by struct update skips the `Voice` variants.
    TypeUpdate,
    /// Geometry as a multiple of a spacing token (`s.s4 * 13.0`): a layout
    /// value under another name.
    SpaceMultiple,
    /// A numeric field of a view's own `const` geometry table.
    ConstTable,
}

impl Kind {
    /// The forms counted only in a view, where a local table or update is style.
    pub(crate) const fn view_only(self) -> bool {
        matches!(
            self,
            Self::Const
                | Self::ColorUpdate
                | Self::TypeUpdate
                | Self::SpaceMultiple
                | Self::ConstTable
        )
    }

    /// The forms that style a control's chrome: a corner and an inset.
    /// Illustration art draws its own shapes, but a button in it still
    /// takes the chrome's radius and padding.
    pub(crate) const fn chrome(self) -> bool {
        matches!(self, Self::Radius | Self::Padding)
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Radius => "radius",
            Self::Blur => "blur",
            Self::Opacity => "opacity",
            Self::Spring => "spring",
            Self::Scale => "scale",
            Self::Padding => "padding",
            Self::Space => "spacing/size",
            Self::Type | Self::TypeStruct => "type",
            Self::Border => "border",
            Self::Hex | Self::ColorStruct => "colour",
            Self::Const => "style constant",
            Self::ColorUpdate => "colour update",
            Self::TypeUpdate => "type update",
            Self::SpaceMultiple => "spacing multiple",
            Self::ConstTable => "geometry table field",
        }
    }

    /// What to use instead.
    pub(crate) const fn advice(self) -> &'static str {
        match self {
            Self::Radius => "use tokens.radius.*",
            Self::Blur => "use the glass material (src/ui/tokens/glass.rs)",
            Self::Opacity | Self::ColorUpdate => "use a wash role or Tokens::alpha",
            Self::Spring | Self::Scale => "use tokens.motion",
            Self::Padding => "use tokens.space.*",
            Self::Space => "use tokens.space.*, tokens.list.* or tokens.icon.*",
            Self::Type | Self::TypeStruct | Self::TypeUpdate => {
                "use a type role (tokens.ty.*) or its Voice variants"
            }
            Self::Border | Self::Hex | Self::ColorStruct => "use a colour role (tokens.roles)",
            Self::Const | Self::ConstTable => "name a token (`= SPACE.s3`), not a literal",
            Self::SpaceMultiple => "use a token, not a multiple of one",
        }
    }
}

/// `.name(` methods and the argument each counts.
const CALLS: &[(Kind, &[&str], Arg)] = &[
    (Kind::Radius, &["radius"], Arg::Digit),
    (Kind::Blur, &["backdrop_blur"], Arg::Digit),
    (
        Kind::Opacity,
        &[
            "opacity",
            "dim",
            "layer_opacity",
            "group_opacity",
            "opacity_motion",
        ],
        Arg::Fraction,
    ),
    (
        Kind::Padding,
        &["p", "px", "py", "pt", "pb", "pl", "pr", "padding"],
        Arg::Nonzero,
    ),
    (
        Kind::Space,
        &[
            "m", "mx", "my", "mt", "mb", "ml", "mr", "gap", "w", "h", "min_w", "min_h", "max_w",
            "max_h", "size",
        ],
        Arg::Nonzero,
    ),
    (Kind::Type, &["lh", "tracking", "weight"], Arg::Digit),
    (Kind::Border, &["border"], Arg::Digit),
];

/// The rest of a match from the byte after its prefix: where it ends.
type Matcher = fn(&[u8], usize) -> Option<usize>;

/// A literal first argument.
#[derive(Clone, Copy)]
enum Arg {
    /// `7`, `7.0`.
    Digit,
    /// `0.5`, `.5`.
    Fraction,
    /// `14.0`, not `0.0`.
    Nonzero,
}

/// Every literal in `text`: its kind and byte offset.
pub(crate) fn find(text: &str) -> Vec<(Kind, usize)> {
    let body = blank_comments(text);
    let s = body.as_bytes();
    let mut found = Vec::new();
    for &(kind, names, arg) in CALLS {
        found.extend(all(s, b".", |i| call(s, i, names, arg)).map(|at| (kind, at)));
    }
    let forms: [(Kind, &[u8], Matcher); 9] = [
        (Kind::Spring, b"Spring::new(", |_, i| Some(i)),
        (Kind::Scale, b"Transition::scale(", |s, i| {
            arg(s, i, Arg::Fraction)
        }),
        (Kind::TypeStruct, b"TextStyle", type_struct),
        (Kind::Hex, b"0x", hex),
        (Kind::ColorStruct, b"Color", color_struct),
        (Kind::Const, b"const", constant),
        (Kind::ColorUpdate, b"Color", |s, i| update(s, i, false)),
        (Kind::TypeUpdate, b"TextStyle", |s, i| update(s, i, true)),
        (Kind::SpaceMultiple, b"s", space_multiple),
    ];
    for (kind, prefix, rest) in forms {
        found.extend(all(s, prefix, |i| rest(s, i)).map(|at| (kind, at)));
    }
    found.extend(const_tables(s).into_iter().map(|at| (Kind::ConstTable, at)));
    found.sort_by_key(|&(_, at)| at);
    found
}

/// `text` with each whole-line `//` comment blanked to spaces, so offsets
/// and line numbers still point into `text`.
fn blank_comments(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim_start().starts_with("//") {
                " ".repeat(line.len())
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

fn ws(s: &[u8], mut i: usize) -> usize {
    while at(s, i).is_ascii_whitespace() || at(s, i) == 0x0b {
        i += 1;
    }
    i
}

const fn word(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && is_word(s[i]) {
        i += 1;
    }
    i
}

fn lit(s: &[u8], i: usize, text: &[u8]) -> Option<usize> {
    s.get(i..)?.starts_with(text).then_some(i + text.len())
}

fn digit(s: &[u8], i: usize) -> Option<usize> {
    at(s, i).is_ascii_digit().then_some(i + 1)
}

/// `-?[0-9]`.
fn signed_digit(s: &[u8], i: usize) -> Option<usize> {
    lit(s, i, b"-")
        .and_then(|j| digit(s, j))
        .or_else(|| digit(s, i))
}

/// The start of each non-overlapping match: `prefix`, then `rest` from the
/// byte after it, which gives where the match ends.
fn all<'a>(
    s: &'a [u8],
    prefix: &'a [u8],
    rest: impl Fn(usize) -> Option<usize> + 'a,
) -> impl Iterator<Item = usize> + 'a {
    spans(s, prefix, rest).map(|(start, _)| start)
}

/// Each non-overlapping match of [`all`], with where it ends.
fn spans<'a>(
    s: &'a [u8],
    prefix: &'a [u8],
    rest: impl Fn(usize) -> Option<usize> + 'a,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(offset) = s
            .get(from..)?
            .windows(prefix.len())
            .position(|w| w == prefix)
        {
            let start = from + offset;
            if let Some(end) = rest(start + prefix.len()) {
                from = end;
                return Some((start, end));
            }
            from = start + 1;
        }
        None
    })
}

/// `name(` then a literal argument, after the `.`.
fn call(s: &[u8], i: usize, names: &[&str], kind: Arg) -> Option<usize> {
    let mut j = i;
    while at(s, j).is_ascii_lowercase() || at(s, j) == b'_' {
        j += 1;
    }
    let name = std::str::from_utf8(&s[i..j]).ok()?;
    if !names.contains(&name) {
        return None;
    }
    arg(s, lit(s, j, b"(")?, kind)
}

fn arg(s: &[u8], i: usize, kind: Arg) -> Option<usize> {
    let i = ws(s, i);
    match kind {
        Arg::Digit => digit(s, i),
        Arg::Fraction => {
            let dot = lit(s, i, b"0.").or_else(|| lit(s, i, b"."))?;
            digit(s, dot)
        }
        Arg::Nonzero => {
            let b = at(s, i);
            if !(b'1'..=b'9').contains(&b) {
                return None;
            }
            let mut j = i + 1;
            while at(s, j).is_ascii_digit() || at(s, j) == b'.' {
                j += 1;
            }
            Some(j)
        }
    }
}

/// After `{`, the text up to the next brace (`[^}]*`, or `[^{}]*`).
fn region(s: &[u8], open: usize, stop_at_open: bool) -> &[u8] {
    let rest = &s[open..];
    let end = rest
        .iter()
        .position(|&b| b == b'}' || (stop_at_open && b == b'{'))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The end of the last `size\s*:` in `r`.
fn last_size_field(r: &[u8]) -> Option<usize> {
    (0..r.len()).rev().find_map(|i| {
        lit(r, i, b"size")
            .map(|j| ws(r, j))
            .and_then(|j| lit(r, j, b":"))
    })
}

/// `TextStyle { ... size: ...` before the struct closes.
fn type_struct(s: &[u8], i: usize) -> Option<usize> {
    let open = lit(s, ws(s, i), b"{")?;
    last_size_field(region(s, open, false)).map(|end| open + end)
}

/// `0x` and six hex digits, not glued to a word.
fn hex(s: &[u8], i: usize) -> Option<usize> {
    let end = i + 6;
    let digits = s.get(i..end)?;
    (digits.iter().all(u8::is_ascii_hexdigit) && !is_word(at(s, end))).then_some(end)
}

/// `Color { r:`.
fn color_struct(s: &[u8], i: usize) -> Option<usize> {
    let j = lit(s, ws(s, i), b"{")?;
    let j = lit(s, ws(s, j), b"r")?;
    lit(s, ws(s, j), b":")
}

/// `const NAME: f32|TextStyle|Color = <literal>`.
fn constant(s: &[u8], i: usize) -> Option<usize> {
    let j = ws(s, i);
    if j == i || !is_word(at(s, j)) {
        return None;
    }
    let j = ws(s, lit(s, ws(s, word(s, j)), b":")?);
    let j = [&b"f32"[..], b"TextStyle", b"Color"]
        .iter()
        .find_map(|ty| lit(s, j, ty))?;
    let j = ws(s, lit(s, ws(s, j), b"=")?);
    signed_digit(s, j)
        .or_else(|| lit(s, j, b"TextStyle::new"))
        .or_else(|| lit(s, ws(s, lit(s, j, b"Color")?), b"{"))
}

/// `Color { ..base }` or `TextStyle { ..role }` without a `size:` field.
fn update(s: &[u8], i: usize, no_size: bool) -> Option<usize> {
    let open = lit(s, ws(s, i), b"{")?;
    let r = region(s, open, true);
    if no_size && last_size_field(r).is_some() {
        return None;
    }
    let last = r.windows(2).rposition(|w| w == b"..")?;
    Some(open + last + 2)
}

/// `\b(s|space).field * <digit>`, after the `s`.
fn space_multiple(s: &[u8], i: usize) -> Option<usize> {
    let start = i - 1;
    if start > 0 && is_word(s[start - 1]) {
        return None;
    }
    let j = lit(s, i, b".").or_else(|| lit(s, i, b"pace."))?;
    let end = word(s, j);
    if end == j {
        return None;
    }
    digit(s, ws(s, lit(s, ws(s, end), b"*")?))
}

/// The numeric fields of each `const NAME: Type = Type { ... }` table.
fn const_tables(s: &[u8]) -> Vec<usize> {
    let mut fields = Vec::new();
    let head = |i: usize| {
        let boundary = i == b"const".len() || !is_word(s[i - b"const".len() - 1]);
        boundary.then(|| table_head(s, i)).flatten()
    };
    for (_, open) in spans(s, b"const", head) {
        let mut depth = 1;
        let mut end = open;
        while depth > 0 && end < s.len() {
            depth += match s[end] {
                b'{' => 1,
                b'}' => -1,
                _ => 0,
            };
            end += 1;
        }
        fields.extend(
            numeric_fields(&s[open..end])
                .into_iter()
                .map(|at| open + at),
        );
    }
    fields
}

/// `\s+NAME\s*:\s*Type\s*=\s*Type\s*{`, after `const`.
fn table_head(s: &[u8], i: usize) -> Option<usize> {
    let j = ws(s, i);
    if j == i || !is_word(at(s, j)) {
        return None;
    }
    let j = ws(s, lit(s, ws(s, word(s, j)), b":")?);
    let type_name = |j: usize| at(s, j).is_ascii_uppercase().then(|| word(s, j));
    let j = ws(s, lit(s, ws(s, type_name(j)?), b"=")?);
    lit(s, ws(s, type_name(j)?), b"{")
}

/// `\bname\s*:\s*-?[0-9][0-9_.]*(f32)?\s*[,}]` in `r`.
fn numeric_fields(r: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < r.len() {
        let starts_word = is_word(r[i]) && (i == 0 || !is_word(r[i - 1]));
        if let Some(end) = starts_word.then(|| numeric_field(r, i)).flatten() {
            found.push(i);
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

fn numeric_field(r: &[u8], i: usize) -> Option<usize> {
    let j = ws(r, lit(r, ws(r, word(r, i)), b":")?);
    let mut j = signed_digit(r, j)?;
    while at(r, j).is_ascii_digit() || matches!(at(r, j), b'_' | b'.') {
        j += 1;
    }
    let j = ws(r, lit(r, j, b"f32").unwrap_or(j));
    matches!(at(r, j), b',' | b'}').then_some(j + 1)
}
