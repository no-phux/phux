//! The page's files. A release carries them; [`NAMED`] names a directory with
//! others.

use std::borrow::Cow;
use std::path::PathBuf;

const NAMED: &str = "PHUX_WEB_PAGE";

include!(concat!(env!("OUT_DIR"), "/web_page.rs"));

/// One file, as a browser is told of it.
pub(super) struct File {
    pub(super) kind: &'static str,
    pub(super) is_packed: bool,
    pub(super) bytes: Cow<'static, [u8]>,
}

/// What is asked for, the file that it is, and its type. Nothing else is given
/// out.
const FILES: [(&str, &str, &str); 5] = [
    ("/", "index.html", "text/html; charset=utf-8"),
    ("/phux.css", "phux.css", "text/css; charset=utf-8"),
    ("/phux.js", "phux.js", "text/javascript; charset=utf-8"),
    ("/phux.wasm", "phux.wasm.gz", "application/wasm"),
    (
        "/PaperMono-Regular.woff2",
        "PaperMono-Regular.woff2",
        "font/woff2",
    ),
];

pub(super) enum Page {
    Carried,
    Named(PathBuf),
}

impl Page {
    pub(super) fn here() -> Result<Self, &'static str> {
        let named = std::env::var_os(NAMED).filter(|path| !path.is_empty());
        let page = named.map_or(Self::Carried, |path| Self::Named(path.into()));
        let is_whole = FILES.iter().all(|(path, ..)| page.file(path).is_some());
        match page {
            page if is_whole => Ok(page),
            Self::Carried => Err("this phux was built without its page for a browser"),
            Self::Named(_) => Err("PHUX_WEB_PAGE names a directory without the page's files"),
        }
    }

    pub(super) fn file(&self, path: &str) -> Option<File> {
        let (_, name, kind) = FILES.iter().find(|(at, ..)| *at == path)?;
        let bytes = match self {
            Self::Carried => {
                let (_, bytes) = CARRIED.iter().find(|(file, _)| file == name)?;
                Cow::Borrowed(*bytes)
            }
            Self::Named(directory) => Cow::Owned(std::fs::read(directory.join(name)).ok()?),
        };
        Some(File {
            kind,
            is_packed: name.ends_with(".gz"),
            bytes,
        })
    }
}
