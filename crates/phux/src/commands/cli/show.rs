//! `phux show`.

use std::path::PathBuf;

use phux_protocol::v2::host::open::HTML;
use usage::Args;

use crate::commands::{JsonOpt, SpawnSplit};

/// Show a file or a web page as a tile.
#[derive(Debug, Args)]
#[usage(
    about = "Show a file or a web page as a tile",
    long_about = "Show a file or a web page as a tile\n\n\
            Markdown, text, JSON, HTML and pictures, or an `http` or `https` \
            address. The tile opens beside this pane, and its number prints to \
            stdout. The same command again shows what is there now in the same \
            tile.\n\n\
            HTML from a file has no network unless `--network` is given. An \
            address, HTML and SVG need a plugin that shows them where the server \
            runs. The one that comes with phux needs Chrome or Chromium.",
    example = "phux show plan.md",
    example = "phux show localhost:3000",
    example = "make-report | phux show - --name report --type md",
    example = "phux show --follow notes.md"
)]
pub(crate) struct ShowArgs {
    /// A file, `-` for standard input, or an address.
    #[usage(value_name = "FILE|ADDRESS")]
    pub(crate) what: String,

    /// What the tile is called instead of the file's name.
    #[usage(long, value_name = "NAME")]
    pub(crate) name: Option<String>,

    /// What it is, when its name does not say so: `md`, `html`, `text`,
    /// `json`, `svg`, `png`, `jpg`, `gif` or `webp`.
    #[usage(long = "type", value_name = "TYPE")]
    pub(crate) kind: Option<String>,

    /// Let shown HTML reach the network, which includes `localhost` and other
    /// devices near the server.
    #[usage(long)]
    pub(crate) network: bool,

    /// Show the file again whenever it changes, until Ctrl-C.
    #[usage(long)]
    pub(crate) follow: bool,

    /// Open another tile, also when one shows this already.
    #[usage(long)]
    pub(crate) new: bool,

    /// Open it beside this pane instead.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) target: Option<String>,

    /// Open it as a new tab in this session.
    #[usage(long, value_name = "NAME", complete = crate::commands::completers::sessions, conflicts("--target"))]
    pub(crate) session: Option<String>,

    /// `vertical` places it at the side, `horizontal` below.
    #[usage(long, value_enum, default = "vertical")]
    pub(crate) split: SpawnSplit,

    /// Fraction of the split that the other pane keeps.
    #[usage(
        long,
        default = "0.5",
        default_value_t = 0.5,
        validate = "float(value) > 0 && float(value) < 1",
        validate_error = "ratio must be finite and strictly between 0 and 1"
    )]
    pub(crate) ratio: f32,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// What somebody means by `FILE|ADDRESS`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Input,
    File(PathBuf),
    Address(String),
}

impl Source {
    /// A file that is there is that file. What looks like one and is not there
    /// is no address.
    pub(crate) fn read(said: &str) -> Self {
        let path = PathBuf::from(said);
        if said == "-" {
            return Self::Input;
        }
        let is_address = said.contains("://");
        let looks_like_a_file = said.starts_with(['/', '.', '~'])
            || !said.contains(['.', ':']) && said != "localhost" && !said.starts_with("localhost/")
            || path
                .extension()
                .and_then(|end| end.to_str())
                .is_some_and(|end| !said.contains('/') && format_named(end).is_some());
        if !is_address && (path.exists() || looks_like_a_file) {
            Self::File(path)
        } else {
            Self::Address(said.to_owned())
        }
    }
}

/// A drawing, which only a browser draws with all that is in it.
pub(crate) const SVG: &str = "image/svg+xml";

/// All that can be shown, if somebody there opens it.
pub(crate) const FORMATS: [&str; 9] = [
    "text/markdown",
    "text/plain",
    "application/json",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    HTML,
    SVG,
];

/// The format that a name or the end of a file's name stands for.
pub(crate) fn format_named(end: &str) -> Option<&'static str> {
    Some(match end.to_ascii_lowercase().as_str() {
        "md" | "markdown" | "mdx" => "text/markdown",
        "html" | "htm" => HTML,
        "txt" | "text" | "log" | "diff" | "patch" | "csv" => "text/plain",
        "json" => "application/json",
        "svg" => SVG,
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{FORMATS, Source, format_named};

    #[test]
    fn every_type_is_one_that_a_tile_can_be() {
        let all = [
            "md", "HTML", "text", "json", "svg", "png", "jpg", "gif", "webp",
        ];
        for name in all {
            let format = format_named(name).unwrap_or_default();
            assert!(FORMATS.contains(&format), "{name}: {format}");
        }
        for format in phux_document::FORMATS {
            assert!(FORMATS.contains(&format), "{format}");
        }
        assert_eq!(format_named("exe"), None);
    }

    #[test]
    fn a_file_is_no_address_and_an_address_is_no_file() {
        for said in ["plan.md", "./a", "/tmp/a.html", "report", "../b.png"] {
            assert_eq!(Source::read(said), Source::File(said.into()), "{said}");
        }
        for said in [
            "localhost:3000",
            "localhost",
            "phux.sh",
            "phux.sh/docs/a.html",
            "http://a.b/plan.md",
            "127.0.0.1:80",
            "file:///etc/hosts",
        ] {
            assert_eq!(Source::read(said), Source::Address(said.into()), "{said}");
        }
        assert_eq!(Source::read("-"), Source::Input);
    }
}
