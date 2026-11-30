//! [`ShareScope`] and its canonical image and registry grammar.

use std::fmt;

use super::path::{self, PrefixFault};

/// Longest share name, in bytes.
pub const MAX_SHARE_NAME_BYTES: usize = 64;

/// Longest share prefix, in bytes. The same bound as a checkout-relative path.
pub const MAX_SHARE_PREFIX_BYTES: usize = 4096;

const VERSION: u8 = 1;
const TAG_READ: u8 = 0x01;
const TAG_READ_WRITE: u8 = 0x02;
const TAG_NO_EXPIRY: u8 = 0x00;
const TAG_EXPIRY: u8 = 0x01;

/// Why a canonical share image was refused. No variant carries input bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShareError {
    /// The image ended before a declared field.
    #[error("share image is truncated")]
    Truncated,
    /// Bytes follow the grant.
    #[error("share image has trailing bytes")]
    TrailingBytes,
    /// A version, access, or expiry tag this build does not know.
    #[error("share image tag is unknown")]
    UnknownTag,
    /// A prefix spelling that is longer than its canonical form (`a//b`,
    /// `a/./b`, a trailing `/`).
    #[error("share image is not minimal")]
    NonMinimal,
    /// A name that is empty, too long, or outside `a-z`, `0-9`, and `-`.
    #[error("share name must be 1..=64 bytes of a-z, 0-9, and '-'")]
    InvalidName,
    /// A prefix that leaves the folder, names `.git`, contains NUL, or is
    /// longer than [`MAX_SHARE_PREFIX_BYTES`].
    #[error("share prefix is not a relative path inside the folder")]
    InvalidPrefix,
}

/// Why a registry share string was refused. The message names the rule,
/// never the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShareGrammarError {
    /// Not `read@share:NAME` or `rw@share:NAME[/prefix]`.
    #[error("a share grant must have the form read|rw@share:NAME[/prefix]")]
    Shape,
    /// An access other than `read` or `rw`.
    #[error("a share grant's access is read or rw")]
    UnknownAccess,
    /// A name outside 1..=64 bytes of `a-z`, `0-9`, and `-`.
    #[error("a share name is 1 to 64 bytes of a-z, 0-9, and '-'")]
    InvalidName,
    /// A `..` component.
    #[error("a share prefix cannot contain '..'")]
    DotDot,
    /// An absolute prefix.
    #[error("a share prefix cannot be absolute")]
    Absolute,
    /// A component that names `.git`.
    #[error("a share prefix cannot name .git")]
    DotGit,
    /// A C0 control, DEL, or C1 control.
    #[error("a share prefix cannot contain a control character")]
    Control,
    /// Longer than [`MAX_SHARE_PREFIX_BYTES`].
    #[error("a share prefix is at most 4096 bytes")]
    TooLong,
    /// `a//b`, `a/./b`, or a trailing `/`.
    #[error("a share prefix must be a canonical relative path")]
    NonCanonical,
}

/// Read or read-write access to the named prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareAccess {
    /// Read the prefix.
    Read,
    /// Read and write the prefix.
    ReadWrite,
}

impl ShareAccess {
    const fn tag(self) -> u8 {
        match self {
            Self::Read => TAG_READ,
            Self::ReadWrite => TAG_READ_WRITE,
        }
    }

    const fn from_tag(tag: u8) -> Result<Self, ShareError> {
        match tag {
            TAG_READ => Ok(Self::Read),
            TAG_READ_WRITE => Ok(Self::ReadWrite),
            _ => Err(ShareError::UnknownTag),
        }
    }

    const fn grammar(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "rw",
        }
    }
}

impl fmt::Display for ShareAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.grammar())
    }
}

/// A share folder name: 1..=64 bytes of `a-z`, `0-9`, and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareName(String);

impl ShareName {
    fn parse(name: &str) -> Result<Self, ShareGrammarError> {
        if is_share_name(name) {
            Ok(Self(name.to_owned()))
        } else {
            Err(ShareGrammarError::InvalidName)
        }
    }

    fn from_canonical(name: &str) -> Result<Self, ShareError> {
        if is_share_name(name) {
            Ok(Self(name.to_owned()))
        } else {
            Err(ShareError::InvalidName)
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ShareName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_share_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=MAX_SHARE_NAME_BYTES).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// A prefix inside one share folder. Empty names the folder itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SharePath(String);

impl SharePath {
    /// A checked prefix. Empty names the share folder itself.
    ///
    /// The path must already be canonical: `a//b`, `a/./b`, and a trailing
    /// `/` are refused, not rewritten. Callers that compare with
    /// [`ShareScope::covers`] pass this value; containment is component by
    /// component.
    ///
    /// # Errors
    ///
    /// The first [`ShareGrammarError`] rule `path` breaks.
    pub fn parse(path: &str) -> Result<Self, ShareGrammarError> {
        path::check_prefix(path).map_err(grammar_fault)?;
        Ok(Self(path.to_owned()))
    }

    fn from_canonical(path: &str) -> Result<Self, ShareError> {
        match path::check_prefix(path) {
            Ok(()) => Ok(Self(path.to_owned())),
            Err(PrefixFault::NonCanonical) => Err(ShareError::NonMinimal),
            Err(_) => Err(ShareError::InvalidPrefix),
        }
    }

    /// The prefix as text. Empty names the share folder itself.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SharePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn components(path: &str) -> Vec<&str> {
    if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    }
}

const fn grammar_fault(fault: PrefixFault) -> ShareGrammarError {
    match fault {
        PrefixFault::Control => ShareGrammarError::Control,
        PrefixFault::TooLong => ShareGrammarError::TooLong,
        PrefixFault::Absolute => ShareGrammarError::Absolute,
        PrefixFault::DotDot => ShareGrammarError::DotDot,
        PrefixFault::DotGit => ShareGrammarError::DotGit,
        PrefixFault::NonCanonical => ShareGrammarError::NonCanonical,
    }
}

/// One folder-scoped share grant.
///
/// `expires_at` is a Unix second, when the grant has one. The registry
/// grammar does not spell it; the canonical image does. A decoded grant
/// keeps the expiry it was given and never invents one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareScope {
    /// The one share folder this grant names.
    pub share: ShareName,
    /// The path inside [`Self::share`]. Empty names the folder itself.
    pub prefix: SharePath,
    /// Read, or read and write.
    pub access: ShareAccess,
    /// Unix expiry, if the grant expires.
    pub expires_at: Option<u64>,
}

impl ShareScope {
    /// Parse `read@share:NAME[/prefix]` or `rw@share:NAME[/prefix]`.
    ///
    /// The result has no expiry. Call [`Self::with_expiry`] to set one.
    ///
    /// # Errors
    ///
    /// The first [`ShareGrammarError`] rule the string breaks.
    pub fn parse(text: &str) -> Result<Self, ShareGrammarError> {
        let (access, target) = text.split_once('@').ok_or(ShareGrammarError::Shape)?;
        let access = match access {
            "read" => ShareAccess::Read,
            "rw" => ShareAccess::ReadWrite,
            _ => return Err(ShareGrammarError::UnknownAccess),
        };
        let target = target
            .strip_prefix("share:")
            .ok_or(ShareGrammarError::Shape)?;
        Self::from_access_target(access, target)
    }

    /// A grant of `access` on `NAME` or `NAME/prefix`, with no expiry.
    ///
    /// # Errors
    ///
    /// The first [`ShareGrammarError`] rule `target` breaks.
    pub fn from_target(access: ShareAccess, target: &str) -> Result<Self, ShareGrammarError> {
        Self::from_access_target(access, target)
    }

    /// `self` with `expires_at` instead of the expiry it had.
    #[must_use]
    pub const fn with_expiry(mut self, expires_at: Option<u64>) -> Self {
        self.expires_at = expires_at;
        self
    }

    /// Whether the grant still admits at Unix time `now`.
    ///
    /// A grant with no expiry is current. An expiry equal to `now` has
    /// passed: the grant admits only while `now` is strictly earlier.
    #[must_use]
    pub fn is_current_at(&self, now: i64) -> bool {
        self.expires_at
            .is_none_or(|expires| u64::try_from(now).is_ok_and(|now| now < expires))
    }

    /// Whether `path` is this grant's prefix or a path inside it.
    ///
    /// Comparison is component by component, so a grant on `a` covers `a/b`
    /// and does not cover `ab` or `ab/x`. The share root covers every path
    /// in the folder.
    #[must_use]
    pub fn covers(&self, path: &SharePath) -> bool {
        let grant = components(self.prefix.as_str());
        let target = components(path.as_str());
        target.starts_with(grant.as_slice())
    }

    /// The canonical bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(VERSION);
        out.push(self.access.tag());
        match self.expires_at {
            None => out.push(TAG_NO_EXPIRY),
            Some(expires) => {
                out.push(TAG_EXPIRY);
                out.extend_from_slice(&expires.to_be_bytes());
            }
        }
        let name = self.share.as_str().as_bytes();
        // A validated name is 1..=64 bytes, so the length fits in a `u8`.
        out.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
        out.extend_from_slice(name);
        let prefix = self.prefix.as_str().as_bytes();
        let len = u16::try_from(prefix.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(prefix);
        out
    }

    /// Decode a canonical image, refusing every non-canonical one.
    ///
    /// # Errors
    ///
    /// A [`ShareError`] naming the first rule the image breaks.
    pub fn decode(bytes: &[u8]) -> Result<Self, ShareError> {
        let mut reader = Reader::new(bytes);
        if reader.u8()? != VERSION {
            return Err(ShareError::UnknownTag);
        }
        let access = ShareAccess::from_tag(reader.u8()?)?;
        let expires_at = match reader.u8()? {
            TAG_NO_EXPIRY => None,
            TAG_EXPIRY => Some(reader.u64()?),
            _ => return Err(ShareError::UnknownTag),
        };
        let name_len = usize::from(reader.u8()?);
        let name =
            std::str::from_utf8(reader.take(name_len)?).map_err(|_| ShareError::InvalidName)?;
        let share = ShareName::from_canonical(name)?;
        let prefix_len = usize::from(reader.u16()?);
        let prefix =
            std::str::from_utf8(reader.take(prefix_len)?).map_err(|_| ShareError::InvalidPrefix)?;
        let prefix = SharePath::from_canonical(prefix)?;
        reader.finish()?;
        Ok(Self {
            share,
            prefix,
            access,
            expires_at,
        })
    }

    fn from_access_target(access: ShareAccess, target: &str) -> Result<Self, ShareGrammarError> {
        if target.starts_with('/') {
            return Err(ShareGrammarError::Absolute);
        }
        let (name, prefix) = match target.split_once('/') {
            Some((name, prefix)) => {
                if prefix.is_empty() {
                    return Err(ShareGrammarError::NonCanonical);
                }
                (name, prefix)
            }
            None => (target, ""),
        };
        Ok(Self {
            share: ShareName::parse(name)?,
            prefix: SharePath::parse(prefix)?,
            access,
            expires_at: None,
        })
    }
}

impl fmt::Display for ShareScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.prefix.as_str().is_empty() {
            write!(f, "{}@share:{}", self.access, self.share)
        } else {
            write!(f, "{}@share:{}/{}", self.access, self.share, self.prefix)
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    const fn take(&mut self, len: usize) -> Result<&'a [u8], ShareError> {
        if self.bytes.len() < len {
            return Err(ShareError::Truncated);
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, ShareError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ShareError> {
        let raw = self.take(2)?;
        Ok(u16::from_be_bytes([raw[0], raw[1]]))
    }

    fn u64(&mut self) -> Result<u64, ShareError> {
        let raw = self.take(8)?;
        Ok(u64::from_be_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]))
    }

    const fn finish(&self) -> Result<(), ShareError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(ShareError::TrailingBytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(text: &str) -> ShareScope {
        ShareScope::parse(text).expect("grant")
    }

    #[test]
    fn grammar_round_trips_and_malformed_images_are_refused() {
        let read = grant("read@share:notes");
        assert_eq!(read.to_string(), "read@share:notes");
        assert_eq!(ShareScope::parse(&read.to_string()).unwrap(), read);
        assert!(read.expires_at.is_none());
        let rw = grant("rw@share:notes/docs/a");
        assert_eq!(rw.prefix.as_str(), "docs/a");
        assert!(rw.encode().len() > 4);

        let timed = read.clone().with_expiry(Some(1_700_000_000));
        let bytes = timed.encode();
        assert_eq!(ShareScope::decode(&bytes).unwrap(), timed);
        assert_eq!(ShareScope::decode(&bytes).unwrap().encode(), bytes);

        let open = read.encode();
        assert_eq!(ShareScope::decode(&open).unwrap(), read);

        let mut truncated = bytes.clone();
        truncated.pop();
        assert_eq!(ShareScope::decode(&truncated), Err(ShareError::Truncated));
        assert_eq!(ShareScope::decode(&[]), Err(ShareError::Truncated));

        let mut trailing = bytes.clone();
        trailing.push(0xff);
        assert_eq!(
            ShareScope::decode(&trailing),
            Err(ShareError::TrailingBytes)
        );

        let mut unknown = bytes;
        unknown[0] = 0x02;
        assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));
        unknown[0] = VERSION;
        unknown[1] = 0x03;
        assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));
        unknown[1] = TAG_READ;
        unknown[2] = 0x7f;
        assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));

        let non_minimal =
            ShareScope::from_target(ShareAccess::Read, "notes/docs/").expect_err("trailing slash");
        assert_eq!(non_minimal, ShareGrammarError::NonCanonical);
        let image = canonical_with_prefix("notes", "docs/");
        assert_eq!(ShareScope::decode(&image), Err(ShareError::NonMinimal));
        let dotted = canonical_with_prefix("notes", "a/./b");
        assert_eq!(ShareScope::decode(&dotted), Err(ShareError::NonMinimal));
        let doubled = canonical_with_prefix("notes", "a//b");
        assert_eq!(ShareScope::decode(&doubled), Err(ShareError::NonMinimal));
        let control = canonical_with_prefix("notes", "a\u{1b}b");
        assert_eq!(ShareScope::decode(&control), Err(ShareError::InvalidPrefix));
    }

    #[test]
    fn grammar_refusals_cover_escape_and_length() {
        let refusals = [
            ("", ShareGrammarError::Shape),
            ("read", ShareGrammarError::Shape),
            ("observe@share:notes", ShareGrammarError::UnknownAccess),
            ("read@notes", ShareGrammarError::Shape),
            ("read@share:", ShareGrammarError::InvalidName),
            ("read@share:Notes", ShareGrammarError::InvalidName),
            ("read@share:notes/", ShareGrammarError::NonCanonical),
            ("read@share:notes/a//b", ShareGrammarError::NonCanonical),
            ("read@share:notes/a/./b", ShareGrammarError::NonCanonical),
            ("read@share:notes/..", ShareGrammarError::DotDot),
            ("read@share:notes/a/../b", ShareGrammarError::DotDot),
            ("read@share:/notes", ShareGrammarError::Absolute),
            ("read@share:notes/.git", ShareGrammarError::DotGit),
            ("read@share:notes/.GIT", ShareGrammarError::DotGit),
            ("read@share:notes/git~1", ShareGrammarError::DotGit),
            ("read@share:notes/.g\u{200c}it", ShareGrammarError::DotGit),
            ("read@share:notes/a\u{0}b", ShareGrammarError::Control),
            ("read@share:notes/a\nb", ShareGrammarError::Control),
            ("read@share:notes/a\u{1b}b", ShareGrammarError::Control),
            ("read@share:notes/a\u{7f}b", ShareGrammarError::Control),
            ("read@share:notes/a\u{85}b", ShareGrammarError::Control),
            ("read@share:notes/a\u{9f}b", ShareGrammarError::Control),
        ];
        for (text, expected) in refusals {
            assert_eq!(ShareScope::parse(text), Err(expected), "{text:?}");
        }
        let long_name = format!("read@share:{}", "a".repeat(MAX_SHARE_NAME_BYTES + 1));
        assert_eq!(
            ShareScope::parse(&long_name),
            Err(ShareGrammarError::InvalidName)
        );
        let long_prefix = format!(
            "read@share:notes/{}",
            "a".repeat(MAX_SHARE_PREFIX_BYTES + 1)
        );
        assert_eq!(
            ShareScope::parse(&long_prefix),
            Err(ShareGrammarError::TooLong)
        );
        let exact = format!("read@share:{}", "b".repeat(MAX_SHARE_NAME_BYTES));
        assert!(ShareScope::parse(&exact).is_ok());
    }

    #[test]
    fn a_grant_covers_its_prefix_component_wise() {
        let nested = grant("read@share:notes/a");
        assert!(nested.covers(&SharePath::parse("a").unwrap()));
        assert!(nested.covers(&SharePath::parse("a/b").unwrap()));
        assert!(!nested.covers(&SharePath::parse("ab").unwrap()));
        assert!(!nested.covers(&SharePath::parse("ab/x").unwrap()));
        // Case is significant: `a` does not cover `A/x`.
        assert!(!nested.covers(&SharePath::parse("A/x").unwrap()));
        assert!(!nested.covers(&SharePath::parse("").unwrap()));
        let root = grant("rw@share:notes");
        assert!(root.covers(&SharePath::parse("ab/x").unwrap()));
        assert!(root.covers(&SharePath::parse("").unwrap()));
    }

    #[test]
    fn expiry_is_honoured_and_not_invented() {
        let open = grant("rw@share:notes/docs");
        assert!(open.is_current_at(i64::MAX));
        let timed = open.with_expiry(Some(50));
        assert!(timed.is_current_at(49));
        assert!(!timed.is_current_at(50));
        assert!(!timed.is_current_at(51));
        assert_eq!(
            ShareScope::decode(&timed.encode()).unwrap().expires_at,
            Some(50)
        );
    }

    /// Build a version-1 read image whose prefix bytes are exactly `prefix`,
    /// including spellings the decoder must refuse.
    fn canonical_with_prefix(name: &str, prefix: &str) -> Vec<u8> {
        let mut out = vec![VERSION, TAG_READ, TAG_NO_EXPIRY];
        out.push(u8::try_from(name.len()).unwrap());
        out.extend_from_slice(name.as_bytes());
        let len = u16::try_from(prefix.len()).unwrap();
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(prefix.as_bytes());
        out
    }
}
