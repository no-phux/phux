//! The generated environment-variable reference, rendered from the
//! canonical table in `crate::environment` — the same table the
//! `phux help environment` topic renders from, so the page and the topic
//! cannot disagree.

use crate::environment::ENV_VARS;
use crate::environment::reserved::{FAMILIES, RESERVED};

use super::Page;

/// Render `docs/reference/environment.md`.
pub(crate) fn page() -> Page {
    use std::fmt::Write as _;

    let mut body = String::from(
        "Every environment variable the `phux` binary reads, from the \
         canonical in-code table that also renders `phux help environment`. \
         A flag always wins over its variable (`--socket` over `PHUX_SOCKET`, \
         `phux server --quic` over `PHUX_QUIC_ADDR`).\n\n\
         | Variable | Meaning |\n\
         |---|---|\n",
    );
    for spec in ENV_VARS {
        let meaning = spec.lines.join(" ").replace('|', "\\|");
        let _ = writeln!(body, "| `{}` | {meaning} |", spec.name);
    }
    body.push_str(
        "\nRun `phux server --listen 127.0.0.1:8787` to expose a port, with \
         `[policy] mode = \"paired\"` in config.toml; see `phux server --help` \
         for the remote and TLS details.\n",
    );
    body.push_str(
        "\n## The `PHUX_` prefix\n\n\
         phux owns every name that starts with `PHUX_`. A plugin, a distro or a \
         script of your own names its variables another way. The table above is \
         what you set; the names below are set by phux for the programs it runs, \
         or belong to its installer and its repository. A `PHUX_*` variable that \
         is on neither list is a typo or comes from another version: `phux` says \
         so on a terminal, and `phux doctor` lists it.\n",
    );
    for group in RESERVED {
        let names: Vec<String> = group.names.iter().map(|name| format!("`{name}`")).collect();
        let _ = write!(
            body,
            "\n### {}\n\n{}\n\n{}\n",
            group.title,
            group.about,
            names.join(", ")
        );
    }
    body.push_str("\n### Open names\n\n");
    for (prefix, suffix, meaning) in FAMILIES {
        let _ = writeln!(body, "- `{prefix}*{suffix}`: {meaning}.");
    }

    Page {
        file: "environment.md",
        title: "Environment variables",
        summary: "Every environment variable phux reads, sets or reserves under the PHUX_ prefix.",
        lede: "Environment variables phux reads. `phux help environment` prints the same table.",
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::{ENV_VARS, page};

    #[test]
    fn environment_page_has_a_row_per_variable() {
        let page = page();
        for spec in ENV_VARS {
            assert!(
                page.body.contains(&format!("| `{}` |", spec.name)),
                "generated environment reference has no row for {}",
                spec.name
            );
        }
        let rows = page
            .body
            .lines()
            .filter(|line| line.starts_with("| `"))
            .count();
        assert_eq!(
            rows,
            ENV_VARS.len(),
            "row count must match the canonical table exactly"
        );
    }
}
