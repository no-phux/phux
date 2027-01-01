//! The page's files. A release carries them; [`NAMED`] names a directory with
//! others.

use std::borrow::Cow;
use std::path::PathBuf;

use crate::commands::carried::Carried;

const NAMED: &str = "PHUX_WEB_PAGE";

#[cfg(web_page)]
static CARRIED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/web_page"));
#[cfg(not(web_page))]
static CARRIED: &[u8] = &[];

/// One file of `phux.page`, which `web-app build` (tools/src/blood) writes: a
/// line `NAME LENGTH` for each file, an empty line, then the files in that
/// order.
fn one_of(page: &'static [u8], name: &str) -> Option<&'static [u8]> {
    let head = page.windows(2).position(|end| end == b"\n\n")?;
    let mut at = head + 2;
    for line in str::from_utf8(&page[..head]).ok()?.lines() {
        let (file, length) = line.split_once(' ')?;
        let end = at.checked_add(length.parse().ok()?)?;
        let bytes = page.get(at..end)?;
        if file == name {
            return Some(bytes);
        }
        at = end;
    }
    None
}

/// One file, as a browser is told of it.
pub(super) struct File {
    pub(super) kind: &'static str,
    pub(super) is_packed: bool,
    pub(super) bytes: Cow<'static, [u8]>,
}

/// What is asked for, the file that it is, and its type. Nothing else is given
/// out.
const FILES: [(&str, &str, &str); 6] = [
    ("/", "index.html", "text/html; charset=utf-8"),
    ("/phux.css", "phux.css", "text/css; charset=utf-8"),
    ("/phux.js", "phux.js", "text/javascript; charset=utf-8"),
    ("/phux.wasm", "phux.wasm.gz", "application/wasm"),
    ("/Icons.ttf", "Icons.ttf.gz", "font/ttf"),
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
                let page = Carried::read(std::hint::black_box(CARRIED))?;
                Cow::Borrowed(one_of(page.bytes, name)?)
            }
            Self::Named(directory) => Cow::Owned(std::fs::read(directory.join(name)).ok()?),
        };
        Some(File {
            kind,
            is_packed: std::path::Path::new(name)
                .extension()
                .is_some_and(|end| end == "gz"),
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_found_by_its_name_and_ends_where_it_should() {
        let page = b"a 2\nb.gz 3\nc 0\n\nhi\n\nx";
        assert_eq!(one_of(page, "a"), Some(&b"hi"[..]));
        assert_eq!(one_of(page, "b.gz"), Some(&b"\n\nx"[..]));
        assert_eq!(one_of(page, "c"), Some(&b""[..]));
        assert_eq!(one_of(page, "d"), None);
        for bad in [
            &b"a 9\n\nhi"[..],
            b"a -1\n\nhi",
            b"a\n\nhi",
            b"a 2\nhi",
            b"",
        ] {
            assert_eq!(one_of(bad, "a"), None);
        }
    }
}
