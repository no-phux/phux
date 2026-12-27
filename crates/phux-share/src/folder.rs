//! The folder: which paths there are in it, and reading and writing one.

use std::fs::File;
use std::io::Read as _;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use phux_beneath::{
    Error, NodeKind, ensure_parent, list_share, open_nofollow_absolute, open_parent, rename_new_at,
    stat_fd, stat_name, walk, write_file,
};
use phux_protocol::share::path::{
    DEFAULT_EXCLUDES, SharePath, is_dotgit, is_excluded_name, path_is_excluded,
    share_exclude_fault, validate_share_root,
};
use sha2::{Digest as _, Sha256};

use crate::words::{
    Base, Done, Edit, Entry, Kind, Listing, MOST_BYTES, MOST_NAMES, Move, Options, Version,
};

/// Why not, for whoever asked. It never names a path outside of the share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct No(pub String);

impl No {
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}

impl From<Error> for No {
    fn from(why: Error) -> Self {
        // An error of the system has no path but the one that was asked for.
        Self(why.to_string())
    }
}

pub(crate) type Result<T, E = No> = std::result::Result<T, E>;

/// The most names of one folder that are looked at.
pub(crate) const MOST_LOOKED_AT: usize = 100_000;

/// How a folder in it is opened, and how a file is: without waiting for the
/// other end of a pipe.
pub(crate) const FOLDER: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
pub(crate) const FILE: libc::c_int =
    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

#[derive(Debug)]
pub(crate) struct Folder {
    root: OwnedFd,
    only: Option<SharePath>,
    leave_out: Vec<String>,
}

pub(crate) fn version(bytes: &[u8]) -> Version {
    Version {
        version: hex::encode(Sha256::digest(bytes)),
        size: bytes.len() as u64,
    }
}

impl Folder {
    /// Open what `options` name. It is held from then on: another folder at the
    /// same path is not this one.
    pub(crate) fn open(options: &Options, home: Option<&Path>) -> Result<Self> {
        let path = PathBuf::from(&options.folder);
        validate_share_root(&path, home)
            .map_err(|why| No::new(format!("this folder can't be shared: it {why}")))?;
        let gone = |_| No::new("the folder is not there");
        let path = path.canonicalize().map_err(gone)?;
        let root = open_nofollow_absolute(&path).map_err(|_| No::new("it can't be opened"))?;
        let leave_out = options.leave_out.clone();
        let leave_out =
            leave_out.unwrap_or_else(|| DEFAULT_EXCLUDES.iter().map(ToString::to_string).collect());
        if let Some(why) = share_exclude_fault(&leave_out) {
            return Err(No::new(why));
        }
        let mut folder = Self {
            root,
            only: None,
            leave_out,
        };
        if let Some(only) = &options.only {
            let only = folder.path(only)?;
            if only.as_rel().parent().is_some() {
                return Err(No::new("the one file is in the folder itself"));
            }
            folder.only = Some(only);
        }
        Ok(folder)
    }

    pub(crate) fn root(&self) -> BorrowedFd<'_> {
        self.root.as_fd()
    }

    /// The one file that is shared.
    pub(crate) fn only(&self) -> Option<&str> {
        self.only.as_ref().map(SharePath::as_str)
    }

    /// Whether a name in any folder of it is not shared. Nobody is told of one.
    pub(crate) fn is_left_out(&self, name: &str) -> bool {
        SharePath::parse(name).is_err()
            || is_dotgit(name)
            || is_excluded_name(name, &self.leave_out)
    }

    /// `text` as a path of the share.
    pub(crate) fn path(&self, text: &str) -> Result<SharePath> {
        let path = SharePath::parse(text);
        let path = path.map_err(|why| No::new(format!("{text:?} {why}")))?;
        let is_other = self.only.as_ref().is_some_and(|only| *only != path);
        if is_other || path_is_excluded(&path, &self.leave_out) {
            return Err(No::new(format!(
                "{path} is not shared",
                path = path.as_str()
            )));
        }
        Ok(path)
    }

    /// A folder of it. Empty is the share itself.
    pub(crate) fn folder(&self, text: &str) -> Result<OwnedFd> {
        if text.is_empty() {
            let root = self.root.try_clone();
            return root.map_err(|why| No::new(why.to_string()));
        }
        let path = self.path(text)?;
        Ok(walk(self.root(), path.as_rel(), FOLDER)?)
    }

    pub(crate) fn list(&self, text: &str) -> Result<Listing> {
        let folder = self.folder(text)?;
        let found = list_share(folder, MOST_LOOKED_AT);
        let (found, _) = found.map_err(|why| No::new(why.to_string()))?;
        let is_shown =
            |name: &str| !self.is_left_out(name) && self.only().is_none_or(|only| only == name);
        let found = found.into_iter().filter(|one| is_shown(&one.name));
        let mut entries: Vec<_> = found
            .map(|one| Entry {
                kind: match (one.symlink, one.directory) {
                    (true, _) => Kind::Link,
                    (_, true) => Kind::Folder,
                    _ => Kind::File,
                },
                size: if one.symlink || one.directory {
                    0
                } else {
                    one.size
                },
                name: one.name,
            })
            .collect();
        entries.sort_by(|one, other| one.name.cmp(&other.name));
        let more = entries.len() > MOST_NAMES;
        entries.truncate(MOST_NAMES);
        Ok(Listing { entries, more })
    }

    pub(crate) fn read(&self, text: &str) -> Result<(Version, Vec<u8>)> {
        let path = self.path(text)?;
        let bytes = self.bytes(&path)?;
        Ok((version(&bytes), bytes))
    }

    fn bytes(&self, path: &SharePath) -> Result<Vec<u8>> {
        let file = File::from(walk(self.root(), path.as_rel(), FILE)?);
        check(
            &stat_fd(file.as_fd()).map_err(|why| No::new(why.to_string()))?,
            path,
        )?;
        let mut bytes = Vec::new();
        // It may grow while it is read.
        let read = file.take(MOST_BYTES + 1).read_to_end(&mut bytes);
        read.map_err(|why| No::new(format!("{}: {why}", path.as_str())))?;
        if bytes.len() as u64 > MOST_BYTES {
            return Err(too_large(path));
        }
        Ok(bytes)
    }

    /// The file as it is. `None`: there is none.
    fn now(&self, path: &SharePath) -> Result<Option<Version>> {
        match walk(self.root(), path.as_rel(), FILE) {
            Err(Error::NotFound { .. }) => Ok(None),
            Err(why) => Err(why.into()),
            Ok(_) => Ok(Some(version(&self.bytes(path)?))),
        }
    }

    /// The answer to a change whose base is not what there is.
    pub(crate) fn differs(&self, path: &SharePath, base: &Base) -> Result<Option<Done>> {
        if *base == Base::Any {
            return Ok(None);
        }
        let now = self.now(path)?;
        let fits = match (base, &now) {
            (Base::Is(base), Some(now)) => *base == now.version,
            (Base::Absent, None) => true,
            _ => false,
        };
        Ok((!fits).then_some(Done::Changed(now)))
    }

    pub(crate) fn write(&self, path: &SharePath, base: &Base, bytes: &[u8]) -> Result<Done> {
        if bytes.len() as u64 > MOST_BYTES {
            return Err(too_large(path));
        }
        if let Some(differs) = self.differs(path, base)? {
            return Ok(differs);
        }
        let is_new = *base == Base::Absent;
        match write_file(self.root(), path.as_rel(), bytes, is_new) {
            Ok(_) => Ok(Done::Done(Some(version(bytes)))),
            // Somebody made it since.
            Err(Error::Exists { .. }) => Ok(Done::Changed(self.now(path)?)),
            Err(why) => Err(why.into()),
        }
    }

    pub(crate) fn edit(&self, ask: &Edit) -> Result<Done> {
        let path = self.path(&ask.path)?;
        if ask.old.is_empty() {
            return Err(No::new("the text to replace is empty"));
        }
        let bytes = self.bytes(&path)?;
        let was = version(&bytes);
        if !matches!(&ask.base, Base::Any) && ask.base != Base::Is(was.version.clone()) {
            return Ok(Done::Changed(Some(was)));
        }
        let text = String::from_utf8(bytes);
        let text = text.map_err(|_| No::new(format!("{} is not text", ask.path)))?;
        let mut found = text.match_indices(&*ask.old);
        let at = match (found.next(), found.next()) {
            (Some((at, _)), None) => at,
            (None, _) => return Err(No::new(format!("the text is not in {}", ask.path))),
            _ => {
                return Err(No::new(format!(
                    "the text is in {} more than once",
                    ask.path
                )));
            }
        };
        let text = [&text[..at], &ask.new, &text[at + ask.old.len()..]].concat();
        // Another program may have written it since it was read.
        self.write(&path, &Base::Is(was.version), text.as_bytes())
    }

    pub(crate) fn rename(&self, ask: &Move) -> Result<Done> {
        let (from, to) = (self.path(&ask.from)?, self.path(&ask.to)?);
        if let Some(differs) = self.differs(&from, &ask.base)? {
            return Ok(differs);
        }
        let (from_dir, from_name) = self.file(&from)?;
        let (to_dir, to_name) = ensure_parent(self.root(), to.as_rel())?;
        let dirs = (from_dir.as_fd(), to_dir.as_fd());
        rename_new_at(dirs.0, &from_name, dirs.1, &to_name, to.as_str())?;
        // One over the bound can be moved, though not read.
        Ok(Done::Done(self.now(&to).ok().flatten()))
    }

    /// The folder of a file that may be moved, and its name there.
    pub(crate) fn file(&self, path: &SharePath) -> Result<(OwnedFd, String)> {
        let (dir, name) = open_parent(self.root(), path.as_rel())?;
        let stat = stat_name(dir.as_fd(), &name)?;
        if stat.kind == NodeKind::File && stat.nlink == 1 {
            return Ok((dir, name));
        }
        Err(not_plain(path, stat.kind))
    }
}

fn check(stat: &phux_beneath::FileStat, path: &SharePath) -> Result<()> {
    if stat.kind != NodeKind::File || stat.nlink > 1 {
        return Err(not_plain(path, stat.kind));
    }
    if stat.size > MOST_BYTES {
        return Err(too_large(path));
    }
    Ok(())
}

fn not_plain(path: &SharePath, kind: NodeKind) -> No {
    let what = match kind {
        NodeKind::File => "has another name (a hard link), which may be outside of the share",
        NodeKind::Directory => "is a folder",
        NodeKind::Symlink => "is a link",
        NodeKind::Other => "is not a file",
    };
    No::new(format!("{} {what}", path.as_str()))
}

fn too_large(path: &SharePath) -> No {
    let most = MOST_BYTES / 1024 / 1024;
    No::new(format!(
        "{} is over {most} MiB; `phux download` and `phux upload` take larger files",
        path.as_str()
    ))
}
