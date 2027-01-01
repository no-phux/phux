//! The page's files, as `web-app build` (tools/src/blood) writes them.

use std::borrow::Cow;
use std::path::PathBuf;

/// One file of `phux.page`, which holds them all: a
/// line `NAME LENGTH` for each file, an empty line, then the files in that
/// order.
fn one_of<'a>(page: &'a [u8], name: &str) -> Option<&'a [u8]> {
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
pub(super) struct File<'a> {
    pub(super) kind: &'static str,
    pub(super) is_packed: bool,
    pub(super) bytes: Cow<'a, [u8]>,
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

/// The files of a page, and all of them.
#[expect(missing_debug_implementations, reason = "it has megabytes")]
pub struct Page(Files);

enum Files {
    Packed(Cow<'static, [u8]>),
    Named(PathBuf),
}

impl Page {
    /// The files of `phux.page`.
    ///
    /// # Errors
    ///
    /// One is missing.
    pub fn packed(page: impl Into<Cow<'static, [u8]>>) -> Result<Self, &'static str> {
        let page = Self(Files::Packed(page.into()));
        let none = "this phux was built without its page for a browser";
        page.is_whole().then_some(page).ok_or(none)
    }

    /// The files in a directory.
    ///
    /// # Errors
    ///
    /// One is missing.
    pub fn named(directory: PathBuf) -> Result<Self, &'static str> {
        let page = Self(Files::Named(directory));
        let none = "PHUX_WEB_PAGE names a directory without the page's files";
        page.is_whole().then_some(page).ok_or(none)
    }

    fn is_whole(&self) -> bool {
        FILES.iter().all(|(path, ..)| self.file(path).is_some())
    }

    pub(super) fn file(&self, path: &str) -> Option<File<'_>> {
        let (_, name, kind) = FILES.iter().find(|(at, ..)| *at == path)?;
        let bytes = match &self.0 {
            Files::Packed(page) => Cow::Borrowed(one_of(page, name)?),
            Files::Named(directory) => Cow::Owned(std::fs::read(directory.join(name)).ok()?),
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
        let page: &[u8] = b"a 2\nb.gz 3\nc 0\n\nhi\n\nx";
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
