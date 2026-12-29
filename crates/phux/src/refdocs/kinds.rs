//! What the creators that are part of phux declare, for `docs/reference/kinds.md`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use phux_protocol::v2::Flavor;

use super::Page;
use crate::commands::verbs::verb_label;

/// Render `docs/reference/kinds.md`.
pub(crate) fn page() -> Page {
    let mut body = String::from(
        "`phux --capabilities --json` lists these declarations in `kinds.creators` with \
         `built_in: true`. If a local server answers, `kinds.server_answered` is true and the \
         creators that others wrote follow with `built_in: false`.\n\n\
         A method needs the verbs beside it \
         ([who can do what](../authority.md)). A creator written by you says the same of its own \
         ([write a creator](../creators.md)).\n\n\
         | Creator | Flavor | Verb | Methods |\n|---|---|---|---|\n",
    );
    for creator in crate::capabilities::kinds::built_in() {
        for flavor in &creator.flavors {
            for (verb, methods) in methods(flavor, creator.name.as_str()) {
                let _ = writeln!(
                    body,
                    "| `{}` | `{}` | `{verb}` | {} |",
                    creator.name.as_str(),
                    flavor.name.as_str(),
                    methods.join(", ")
                );
            }
        }
    }
    body.push_str(
        "\nOn Linux, `sh.phux.window` also offers `env` and `ends_with` on `app` for private \
         screens. On macOS, `app` uses the person's screen and requires the `window` class. \
         `window` is one window that is open already, which only macOS shows, and requires that \
         class too. On both systems, `screen` requires the `display` class.\n",
    );
    Page {
        file: "kinds.md",
        title: "Resource kinds",
        summary: "Built-in block creators, their flavors, and what each method needs.",
        lede: "Built-in block creators, their flavors, and what each method needs.",
        body,
    }
}

/// The names of its methods, by what they need. This page is the same on every
/// system, so what only one has is in words below the table.
fn methods(flavor: &Flavor, creator: &str) -> BTreeMap<String, Vec<String>> {
    let only_here = [phux_window::ENV, phux_window::ENDS_WITH];
    let mut by_verb = BTreeMap::<_, Vec<_>>::new();
    for method in &flavor.methods {
        if creator != phux_window::CREATOR || !only_here.contains(&method.name.as_str()) {
            let of_verb = by_verb.entry(verb_label(method)).or_default();
            of_verb.push(format!("`{}`", method.name));
        }
    }
    by_verb
}
