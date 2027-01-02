//! Generated reference documentation behind the hidden `phux
//! gen-reference-docs` subcommand. The pages in docs/reference are those of
//! phux in Blood (`just docs-gen`), and nothing compares these with them.
//! [`pages`] is the single registry, and the index lists exactly these pages. Rendering is deterministic (no timestamps,
//! environment, or terminal width).

pub(crate) mod actions;
pub(crate) mod cli;
pub(crate) mod config;
pub(crate) mod environment;
pub(crate) mod exit_codes;
pub(crate) mod files;
pub(crate) mod hooks;
pub(crate) mod keys;
pub(crate) mod kinds;
pub(crate) mod mcp_inputs;
pub(crate) mod parity;
pub(crate) mod widgets;

/// The warning embedded in every generated page, after the lede.
const GENERATED_MARKER: &str = "<!--\n\
    GENERATED FILE - do not edit. A unit test byte-compares this page\n\
    against `phux gen-reference-docs` output and fails on any drift, so\n\
    hand edits do not survive. Regenerate with `just docs-gen`.\n\
    -->";

/// One generated reference page: identity for the registry and the index,
/// plus the rendered markdown body.
pub(crate) struct Page {
    /// Filename within `docs/reference/`.
    pub(crate) file: &'static str,
    /// H1 title.
    title: &'static str,
    /// One-line description, used by the index page's table.
    summary: &'static str,
    /// One-sentence description under the H1.
    lede: &'static str,
    /// Markdown body following the generated-file marker.
    body: String,
}

impl Page {
    /// The complete file contents: H1, lede, generated-file marker, body --
    /// exactly what the generator writes and the freshness test expects on
    /// disk.
    pub(crate) fn render(&self) -> String {
        let Self {
            title, lede, body, ..
        } = self;
        format!(
            "# {title}\n\
             \n\
             {lede}\n\
             \n\
             {GENERATED_MARKER}\n\
             \n\
             {}\n",
            body.trim_end()
        )
    }
}

/// The full page registry: the index first, then every content page. Add a
/// new generated reference by pushing its `Page` here.
pub(crate) fn pages() -> Vec<Page> {
    let content = vec![
        cli::page(),
        config::page(),
        keys::page(),
        actions::page(),
        widgets::page(),
        hooks::page(),
        exit_codes::page(),
        environment::page(),
        files::page(),
        kinds::page(),
        parity::page(),
    ];
    let mut pages = Vec::with_capacity(content.len() + 1);
    pages.push(index_page(&content));
    pages.extend(content);
    pages
}

/// The `README.md` index over the content pages.
fn index_page(content: &[Page]) -> Page {
    use std::fmt::Write as _;

    let mut body = String::from(
        "| Page | Contents |\n\
         |---|---|\n",
    );
    for page in content {
        let Page {
            file,
            title,
            summary,
            ..
        } = page;
        let _ = writeln!(body, "| [{title}]({file}) | {summary} |");
    }
    body.push_str(
        "\nWorking on phux? Run `just docs-gen` after changing a command, \
         setting, or anything else listed here; a unit test fails until the \
         pages match the binary.\n",
    );
    Page {
        file: "README.md",
        title: "All reference pages",
        summary: "Index of the generated reference pages.",
        lede: "Every page here is generated from the code it describes (the \
               `phux` binary), so it \
               matches what the rest of the docs describe.",
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, pages};

    #[test]
    fn every_page_renders_its_scaffolding() {
        for page in pages() {
            let rendered = page.render();
            let file = page.file;
            assert!(
                rendered.starts_with("# "),
                "{file}: page must open with its H1"
            );
            assert!(
                rendered.contains("GENERATED FILE"),
                "{file}: page must carry the generated-file marker"
            );
            assert!(
                rendered.contains("just docs-gen"),
                "{file}: the marker must name the regeneration remedy"
            );
            assert!(
                rendered.ends_with('\n') && !rendered.ends_with("\n\n"),
                "{file}: page must end with exactly one trailing newline"
            );
        }
    }

    /// The index must route to every content page, so registering a new
    /// renderer cannot silently leave it unlisted.
    #[test]
    fn index_lists_every_content_page() {
        let pages = pages();
        let (index, content): (Vec<&Page>, Vec<&Page>) =
            pages.iter().partition(|page| page.file == "README.md");
        assert_eq!(index.len(), 1, "exactly one index page");
        for page in content {
            assert!(
                index[0].body.contains(&format!("]({})", page.file)),
                "index README.md does not link {}",
                page.file
            );
        }
    }
}
