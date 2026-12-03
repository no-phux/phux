//! The reviewer's side of the bundle: a gallery page and the judgments
//! template. Every path is relative and escaped; nothing names the machine.

use std::fmt::Write as _;

use serde_json::Value;

use super::inventory::FAMILIES;
use super::package::LIMITS;

pub(crate) const JUDGMENTS: &str = "NOT REVIEWED

# Visual review — one concrete UX improvement per tick

- Selected UX category (see clients/rune/VISUAL_REVIEW.md):
- Next category / rotation override and reason:
- Selected surface (inbox / settings / navigation / palette / resources):
- Observed issue (name exact before case and visible symptom):
- Measurable acceptance (geometry, readability, action reachability, etc.):
- UX improvement implemented this tick:
- Before directory / case / PNG SHA-256:
- After directory / case / PNG SHA-256:
- Before → after verdict (improved / unchanged / regressed; explain evidence):
- Regressions checked (other families, phone/desktop, small viewport, 2×, light/dark):
- Independent fresh-context reviewer / frame references / verdict:
- Review findings and resolution / recapture references:
- Remaining issues / follow-up:
- Reviewer and review time:

## UX category rotation

1. Alignment and spacing
2. Hierarchy and readability
3. Density and responsive layout
4. Navigation and discoverability
5. Input and touch ergonomics
6. Feedback, empty/error/loading
7. Motion and perceived responsiveness
8. Accessibility and contrast

Choose the selected and next categories from this rotation. Record any override
and its evidence; the selected surface is a separate choice.

## Compare actual artifacts

Open fresh before and after index.html files side by side. Match case names,
logical viewport and scale, inspect pixels at readable size, then consult each
ordered geometry/accessibility projection. A matching hash, passing renderer
test, or absence of overlap errors is not a visual judgment. Do not collapse
duplicate element paths or treat every overlap as a defect: lossless-clone
normalization and layered UI can intentionally overlap.

## Native proof and limits

Record separate native-device/window evidence for claims involving safe areas,
keyboard/IME, scrolling/touch, screen readers, window integration or real-device
readability. These headless frames and accessibility projections alone do not
qualify those behaviors. List anything not exercised; do not infer a pass.
";

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;margin:1.5rem;background:#eef0f3;color:#18202b}
a{color:#124d9e} .grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,360px),1fr));gap:1rem}
figure{margin:0;padding:1rem;background:white;border:1px solid #bac2cf;border-radius:8px;min-width:0}
img{display:block;max-width:100%;height:auto;margin:auto}
figcaption{margin-top:.75rem;overflow-wrap:anywhere}small{font-size:.75rem}";

/// HTML text or attribute value.
pub(crate) fn escape(text: &str) -> String {
    text.chars()
        .fold(String::with_capacity(text.len()), |mut out, c| {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#x27;"),
                _ => out.push(c),
            }
            out
        })
}

/// A relative path as a URL: every byte but unreserved ones and `/` encoded.
pub(crate) fn url(path: &str) -> String {
    path.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(char::from(b));
        } else {
            _ = write!(out, "%{b:02X}");
        }
        out
    })
}

fn link(path: &str, label: &str) -> String {
    format!("<a href=\"{}\">{}</a>", escape(&url(path)), escape(label))
}

/// A number as `%g` writes it: six significant digits, no trailing zeros.
fn short(value: &Value) -> String {
    let Some(v) = value.as_f64() else {
        return value.to_string();
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a digit count, at least zero"
    )]
    let whole = v.abs().log10().floor().max(0.0) as usize;
    let fixed = format!("{v:.*}", 5_usize.saturating_sub(whole));
    if fixed.contains('.') {
        fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        fixed
    }
}

fn card(case: &Value) -> String {
    let text = |key: &str| case[key].as_str().unwrap_or_default();
    let caption = format!(
        "{} · {} · {} · {}×{} logical · {}×{} pixels · {}×",
        text("scenario"),
        text("theme"),
        text("png"),
        short(&case["logical"][0]),
        short(&case["logical"][1]),
        case["physical"][0],
        case["physical"][1],
        short(&case["scale"]),
    );
    let image = escape(&url(text("png")));
    format!(
        "<figure><a href=\"{image}\"><img loading=\"lazy\" src=\"{image}\" alt=\"{caption}\"></a>\
         <figcaption>{caption}<br>{}<br><small>PNG SHA-256: {}</small></figcaption></figure>",
        link(text("tree"), "Ordered tree"),
        text("pngSha256"),
        caption = escape(&caption),
    )
}

fn title(family: &str) -> String {
    let mut chars = family.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The gallery: every case by family, with its tree and hash.
pub(crate) fn gallery(cases: &[Value]) -> String {
    let sections = FAMILIES.iter().fold(String::new(), |mut out, family| {
        let cards: String = cases
            .iter()
            .filter(|case| case["family"] == *family)
            .map(card)
            .collect();
        _ = write!(
            out,
            "<section id=\"{family}\"><h2>{}</h2><div class=\"grid\">{cards}</div></section>",
            title(family)
        );
        out
    });
    let navigation = FAMILIES
        .iter()
        .map(|family| format!("<a href=\"#{family}\">{}</a>", title(family)))
        .collect::<Vec<_>>()
        .join(" · ");
    format!(
        "<!doctype html>
<html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">
<title>Rune visual review — NOT REVIEWED</title>
<style>
{STYLE}
</style>
<h1>Rune visual review — NOT REVIEWED</h1>
<p>Open before and after galleries side by side; click a frame for its full-size image.
Complete {} with one concrete UX improvement.</p>
<p>{}</p><nav>{navigation}</nav>
{sections}</html>
",
        link("judgments.md", "judgments.md"),
        escape(LIMITS),
    )
}
