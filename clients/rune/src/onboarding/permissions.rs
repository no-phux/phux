//! macOS privacy access for the phux server, without a window: what
//! `phux server permissions` said, which program the access goes to, and the
//! one guided pass through System Settings.
//!
//! - `phux server permissions --json`: `{executable, responsible_path, bundle,
//!   permissions:[{service, status, at_start}]}`, or the bare array.
//!   `bundle` is the installed phux Server (or null), whether or not the
//!   server runs from it.
//! - `phux server permissions --open SERVICE --json`: `{service, url, opened,
//!   path}`; older ones print the path on the last line.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{json, list, string};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    FullDiskAccess,
    ScreenRecording,
    Accessibility,
}

impl Service {
    pub const ALL: [Self; 3] = [
        Self::FullDiskAccess,
        Self::ScreenRecording,
        Self::Accessibility,
    ];

    /// What `phux server permissions` calls it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "full_disk_access",
            Self::ScreenRecording => "screen_recording",
            Self::Accessibility => "accessibility",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "Full Disk Access",
            Self::ScreenRecording => "Screen Recording",
            Self::Accessibility => "Accessibility",
        }
    }

    pub const fn why(self) -> &'static str {
        match self {
            Self::FullDiskAccess => {
                "Lets the shells and agents in phux open files in protected folders."
            }
            Self::ScreenRecording => {
                "Lets agents in phux capture a window or the screen when you ask them to."
            }
            Self::Accessibility => {
                "Lets agents in phux read and drive other apps' controls for you."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    Granted,
    Denied,
    NotDetermined,
    Unknown,
}

impl Grant {
    fn parse(word: Option<&str>) -> Self {
        match word {
            Some("granted") => Self::Granted,
            Some("denied") => Self::Denied,
            Some("not_determined") => Self::NotDetermined,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permissions {
    /// The server's own program file.
    pub executable: Option<String>,
    /// The program macOS charges the server's access to.
    pub responsible_path: Option<String>,
    /// The installed phux Server, when there is one.
    pub bundle: Option<String>,
    pub services: Vec<(Service, Grant)>,
    /// What each was when the server started: what its panes still have.
    pub at_start: Vec<(Service, Grant)>,
}

/// Whether `path` is `bundle` or lies in it. The installed bundle is named
/// through its `Current` link, so a release beside that link counts too.
fn inside(path: &Path, bundle: &Path) -> bool {
    if path.starts_with(bundle) {
        return true;
    }
    let (Some(versions), Some(app)) = (bundle.parent().and_then(Path::parent), bundle.file_name())
    else {
        return false;
    };
    path.strip_prefix(versions).is_ok_and(|rest| {
        rest.components()
            .nth(1)
            .is_some_and(|c| c.as_os_str() == app)
    })
}

/// Where a server runs from and the app it could move into: `executable`
/// and `bundle`.
pub(crate) type Seat = (Option<String>, Option<String>);

impl Permissions {
    /// What a move into phux Server depends on: it is tried once for these.
    pub fn seat(&self) -> Seat {
        (self.executable.clone(), self.bundle.clone())
    }

    pub fn grant(&self, service: Service) -> Grant {
        self.services
            .iter()
            .find(|(s, _)| *s == service)
            .map_or(Grant::Unknown, |(_, g)| *g)
    }

    pub fn granted(&self) -> usize {
        Service::ALL
            .into_iter()
            .filter(|s| self.grant(*s) == Grant::Granted)
            .count()
    }

    /// The first permission still to grant, in the sheet's order.
    pub fn missing(&self) -> Option<Service> {
        Service::ALL
            .into_iter()
            .find(|s| self.grant(*s) != Grant::Granted)
    }

    /// "2 of 3 granted", and "All granted" once they are.
    pub fn progress(&self) -> String {
        let (granted, all) = (self.granted(), Service::ALL.len());
        if granted == all {
            "All granted".to_owned()
        } else {
            format!("{granted} of {all} granted")
        }
    }

    /// Granted since the server started, so not in its panes yet: only a new
    /// server has it.
    pub fn stale(&self, service: Service) -> bool {
        self.grant(service) == Grant::Granted
            && self
                .at_start
                .iter()
                .any(|(s, g)| *s == service && matches!(g, Grant::Denied | Grant::NotDetermined))
    }

    /// Whether a restart is what stands between a grant and the panes.
    pub fn needs_apply(&self) -> bool {
        Service::ALL.into_iter().any(|s| self.stale(s))
    }

    /// Whether phux Server is installed but the server runs from another
    /// file: these answers are then that file's, and `phux upgrade` moves
    /// the server into the app.
    pub fn needs_move(&self) -> bool {
        match (&self.bundle, &self.executable) {
            (Some(bundle), Some(exe)) => !inside(Path::new(exe), Path::new(bundle)),
            _ => false,
        }
    }

    /// The program the access goes to, and so what to drag into a list:
    /// what the server is charged to (the installed app by its lasting name
    /// when that is it), else its own file, else the installed app.
    pub fn target(&self) -> Option<PathBuf> {
        let bundle = self.bundle.as_deref().map(Path::new);
        let charged = self
            .responsible_path
            .as_deref()
            .or(self.executable.as_deref())
            .map(Path::new);
        match (charged, bundle) {
            (Some(path), Some(bundle)) if inside(path, bundle) => Some(bundle.to_owned()),
            (Some(path), _) => Some(path.to_owned()),
            (None, bundle) => bundle.map(Path::to_owned),
        }
    }

    /// Whether Grant asks macOS's own prompt rather than opening Settings:
    /// the service has one, it was never asked, and the grant lands on the
    /// app running as `exe` (the one the server is charged to). The prompt
    /// adds that app to the list, so nothing needs dragging in.
    pub fn prompts_here(&self, service: Service, exe: &Path) -> bool {
        service != Service::FullDiskAccess
            && self.grant(service) == Grant::NotDetermined
            && self
                .responsible_path
                .as_deref()
                .is_some_and(|app| is_app(Path::new(app)) && exe.starts_with(app))
    }
}

/// Whether `path` is an app, which keeps its access across updates when it
/// is signed. Anything else is one exact file.
pub(crate) fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "app")
}

/// The program's name as Finder and System Settings show it.
pub(crate) fn target_name(path: &Path) -> String {
    let name = if is_app(path) {
        path.file_stem()
    } else {
        path.file_name()
    };
    name.map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

pub(crate) fn parse_permissions(bytes: &[u8]) -> Result<Permissions, String> {
    let value = json(bytes)?;
    let rows = list(&value, &["permissions", "services"]);
    let read = |key: &str| -> Vec<(Service, Grant)> {
        rows.iter()
            .filter_map(|row| {
                let id = row["service"].as_str()?;
                let service = Service::ALL.into_iter().find(|s| s.id() == id)?;
                let word = row.get(key)?.as_str();
                Some((service, Grant::parse(word)))
            })
            .collect()
    };
    Ok(Permissions {
        executable: string(&value, "executable"),
        responsible_path: string(&value, "responsible_path"),
        bundle: string(&value, "bundle"),
        services: read("status"),
        at_start: read("at_start"),
    })
}

/// The path `--open` printed: a JSON field when it printed JSON, else its
/// last line when that is a path.
pub(crate) fn parse_opened(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(value) = serde_json::from_str::<Value>(text.trim()) {
        return ["bundle_path", "bundle", "responsible_path", "path"]
            .iter()
            .find_map(|key| string(&value, key));
    }
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    line.starts_with('/').then(|| line.to_owned())
}

/// One guided pass: Grant was pressed once, and from there only System
/// Settings needs the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pass {
    /// A row's own button: this one only. Otherwise every missing one.
    pub only: Option<Service>,
    /// The move into phux Server was tried, or wasn't needed. Never twice,
    /// so the program being granted stays the same to the end.
    pub settled: bool,
    /// The pane now open in System Settings.
    pub open: Option<Service>,
}

/// What a pass does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// `phux upgrade`, then ask again.
    Move,
    /// Show this service's pane.
    Open(Service),
    /// Its pane is open: nothing until the next answer.
    Wait,
    /// `phux server restart`: every grant is in, none of it in the panes
    /// yet, and nothing is running that a restart would lose.
    Restart,
    /// Over.
    Finish,
}

impl Pass {
    /// The next thing to do given the latest answer. `idle`: the server has
    /// nothing running that a restart would interrupt.
    pub fn next(&mut self, perms: &Permissions, idle: bool) -> Do {
        if !std::mem::replace(&mut self.settled, true) && perms.needs_move() {
            return Do::Move;
        }
        let want = self.only.map_or_else(
            || perms.missing(),
            |service| (perms.grant(service) != Grant::Granted).then_some(service),
        );
        match want {
            Some(service) if self.open == Some(service) => Do::Wait,
            Some(service) => {
                self.open = Some(service);
                Do::Open(service)
            }
            None if idle && perms.needs_apply() => Do::Restart,
            None => Do::Finish,
        }
    }
}
