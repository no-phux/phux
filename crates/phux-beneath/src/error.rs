//! Failures from a lexical check or a directory walk.

use std::fmt;
use std::io;

/// Why a path was refused or a walk stopped.
#[derive(Debug)]
pub enum Error {
    /// The text is not a plain relative path.
    Invalid {
        /// The text that was refused.
        path: String,
        /// A short reason, with no path of its own.
        why: &'static str,
    },
    /// A component is missing.
    NotFound {
        /// The path being opened.
        path: String,
    },
    /// A component is a symbolic link.
    Symlink {
        /// The path being opened.
        path: String,
    },
    /// A file has more than one name (`nlink > 1`).
    HardLink {
        /// The path being written.
        path: String,
    },
    /// The destination already exists and the write asked not to replace it.
    Exists {
        /// The path being written.
        path: String,
    },
    /// Anything else, from the OS.
    Io {
        /// The path being opened.
        path: String,
        /// The OS error.
        source: io::Error,
    },
}

/// The class of an [`Error`], without its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The text is not a plain relative path.
    Invalid,
    /// A component is missing.
    NotFound,
    /// A component is a symbolic link.
    Symlink,
    /// A file has more than one name.
    HardLink,
    /// The destination already exists.
    Exists,
    /// An OS error.
    Io,
}

impl Error {
    pub(crate) fn invalid(path: impl Into<String>, why: &'static str) -> Self {
        Self::Invalid {
            path: path.into(),
            why,
        }
    }

    #[cfg(all(unix, feature = "fd"))]
    pub(crate) fn not_found(path: impl Into<String>) -> Self {
        Self::NotFound { path: path.into() }
    }

    #[cfg(all(unix, feature = "fd"))]
    pub(crate) fn symlink(path: impl Into<String>) -> Self {
        Self::Symlink { path: path.into() }
    }

    #[cfg(all(unix, feature = "fd"))]
    pub(crate) fn hard_link(path: impl Into<String>) -> Self {
        Self::HardLink { path: path.into() }
    }

    #[cfg(all(unix, feature = "fd"))]
    pub(crate) fn exists(path: impl Into<String>) -> Self {
        Self::Exists { path: path.into() }
    }

    #[cfg(all(unix, feature = "fd"))]
    pub(crate) fn io(path: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// The class of this error.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid { .. } => ErrorKind::Invalid,
            Self::NotFound { .. } => ErrorKind::NotFound,
            Self::Symlink { .. } => ErrorKind::Symlink,
            Self::HardLink { .. } => ErrorKind::HardLink,
            Self::Exists { .. } => ErrorKind::Exists,
            Self::Io { .. } => ErrorKind::Io,
        }
    }

    /// The short reason, for a caller that maps this into its own error.
    #[must_use]
    pub const fn reason(&self) -> &str {
        match self {
            Self::Invalid { why, .. } => why,
            Self::NotFound { .. } => "does not exist",
            Self::Symlink { .. } => "crosses a symbolic link",
            Self::HardLink { .. } => "has more than one name",
            Self::Exists { .. } => "already exists",
            Self::Io { .. } => "could not open the path",
        }
    }

    /// The OS error, when [`Self::kind`] is [`ErrorKind::Io`].
    #[must_use]
    pub const fn io_source(&self) -> Option<&io::Error> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { path, why } => write!(f, "{path:?} {why}"),
            Self::NotFound { path } => write!(f, "{path} does not exist"),
            Self::Symlink { path } => write!(f, "{path} crosses a symbolic link"),
            Self::HardLink { path } => write!(f, "{path} has more than one name"),
            Self::Exists { path } => write!(f, "{path} already exists"),
            Self::Io { path, source } => write!(f, "could not open {path}: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
