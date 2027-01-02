//! What is installed beside phux and knows only phux 1.x: the integrations of
//! the agents and the old Phux app. Each with what brings it up to date.
//!
//! Nothing is run for it: every one of them writes down its version.

use std::env::var_os;
use std::fs::read_to_string;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Check;

/// Major, minor and patch.
type Version = [u64; 3];

/// One of them, and the last version that knows only 1.x.
struct Known {
    what: &'static str,
    last: Version,
    update: &'static str,
    find: fn(&Places) -> Option<Found>,
}

/// The integrations learned 2.0 in the releases after these. The old app never
/// does: the app of 2.0 takes its place.
const KNOWN: [Known; 6] = [
    Known {
        what: "the phux plugin of Claude Code",
        last: [0, 9, 0],
        update: "claude plugin update phux@phux",
        find: claude,
    },
    Known {
        what: "the phux plugin of Grok",
        last: [0, 5, 6],
        update: "grok plugin update",
        find: grok,
    },
    Known {
        what: "the phux integration of pi",
        last: [0, 13, 1],
        update: "pi update npm:@phux/pi",
        find: pi,
    },
    Known {
        what: "the phux integration of omp",
        last: [0, 9, 4],
        update: "omp plugin upgrade @phux/omp",
        find: omp,
    },
    Known {
        what: "the phux integration of OpenCode",
        last: [0, 16, 4],
        update: "opencode plugin update @phux/opencode",
        find: opencode,
    },
    Known {
        what: "the old Phux app",
        last: [u64::MAX; 3],
        update: "curl -fsSL https://phux.sh/install | sh -s -- --app",
        find: app,
    },
];

struct Found {
    version: Version,
    /// The file that holds it at this version, so that no update moves it.
    pinned: Option<PathBuf>,
}

impl Found {
    fn free(version: &str) -> Option<Self> {
        let version = numbers(version)?;
        Some(Self {
            version,
            pinned: None,
        })
    }
}

/// Where a person's programs keep their things.
struct Places {
    home: PathBuf,
    claude: PathBuf,
    /// The directories that the app can be in.
    apps: Vec<PathBuf>,
}

impl Places {
    fn here() -> Option<Self> {
        let set = |name| {
            var_os(name)
                .map(PathBuf::from)
                .filter(|at| at.is_absolute())
        };
        let home = set("HOME")?;
        let apps = if cfg!(target_os = "macos") {
            vec!["/Applications".into(), home.join("Applications")]
        } else {
            vec![set("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"))]
        };
        let claude = set("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
        Some(Self { home, claude, apps })
    }
}

/// One that is too old, for a person.
pub(crate) struct TooOld {
    says: String,
    remedy: String,
}

impl TooOld {
    pub(crate) fn line(&self) -> String {
        format!("{}: {}", self.says, self.remedy)
    }
}

/// All that are too old for 2.0 on this computer.
pub(crate) fn too_old() -> Vec<TooOld> {
    Places::here().map_or_else(Vec::new, |places| among(&places))
}

pub(super) fn checks() -> Vec<Check> {
    let checks = too_old().into_iter();
    let checks = checks.map(|one| Check::warn("too-old-for-2.0", one.says, one.remedy));
    checks.collect()
}

fn among(places: &Places) -> Vec<TooOld> {
    KNOWN.iter().filter_map(|one| one.look(places)).collect()
}

impl Known {
    fn look(&self, places: &Places) -> Option<TooOld> {
        let found = (self.find)(places).filter(|found| found.version <= self.last)?;
        let [major, minor, patch] = found.version;
        let run = format!("`{}`", self.update);
        let remedy = found.pinned.map_or_else(
            || run.clone(),
            |file| format!("take its version out of {}, then {run}", file.display()),
        );
        Some(TooOld {
            says: format!(
                "{} {major}.{minor}.{patch} does not work with phux 2.0",
                self.what
            ),
            remedy,
        })
    }
}

fn numbers(version: &str) -> Option<Version> {
    let version = version.trim().split(['-', '+']).next()?;
    let parts: Result<Vec<u64>, _> = version.split('.').map(str::parse).collect();
    parts.ok()?.try_into().ok()
}

fn json(file: &Path) -> Option<Value> {
    serde_json::from_str(&read_to_string(file).ok()?).ok()
}

/// The version of a package in its own `package.json`.
fn package(file: &Path) -> Option<Found> {
    Found::free(json(file)?["version"].as_str()?)
}

fn claude(places: &Places) -> Option<Found> {
    let all = json(&places.claude.join("plugins/installed_plugins.json"))?;
    let installed = all["plugins"]["phux@phux"].as_array()?.iter();
    let versions = installed.filter_map(|one| Found::free(one["version"].as_str()?));
    versions.min_by_key(|found| found.version)
}

fn grok(places: &Places) -> Option<Found> {
    let all = json(&places.home.join(".grok/installed-plugins/registry.json"))?;
    let mut repos = all["repos"].as_object()?.values();
    repos.find_map(|repo| Found::free(repo["plugins"]["phux"]["version"].as_str()?))
}

fn pi(places: &Places) -> Option<Found> {
    let agent = places.home.join(".pi/agent");
    let settings = agent.join("settings.json");
    let wanted = wanted(&settings, "@phux/pi")?;
    let mut found = package(&agent.join("npm/node_modules/@phux/pi/package.json"))?;
    found.pinned = (wanted != NEWEST).then_some(settings);
    Some(found)
}

fn omp(places: &Places) -> Option<Found> {
    package(
        &places
            .home
            .join(".omp/plugins/node_modules/@phux/omp/package.json"),
    )
}

/// `OpenCode` 2 keeps one directory for each version that was asked for, and
/// in it one for each time that it was fetched, named after that time.
fn opencode(places: &Places) -> Option<Found> {
    let config = places.home.join(".config/opencode");
    let mut files = ["opencode.json", "opencode.jsonc"]
        .map(|name| config.join(name))
        .into_iter();
    let (file, wanted) = files.find_map(|file| {
        let wanted = wanted(&file, "@phux/opencode")?;
        Some((file, wanted))
    })?;
    let name = format!("opencode@{wanted}");
    let fetched = places.home.join(".cache/opencode/npm/@phux").join(name);
    let times = fetched.read_dir().ok()?.filter_map(|entry| {
        let at = entry.ok()?.path();
        let time: u64 = at.file_name()?.to_str()?.parse().ok()?;
        Some((time, at))
    });
    let (_, newest) = times.max()?;
    let mut found = package(&newest.join("node_modules/@phux/opencode/package.json"))?;
    found.pinned = (wanted != NEWEST).then_some(file);
    Some(found)
}

/// The version that is asked for when nobody names one.
const NEWEST: &str = "latest";

/// The version of the package that `file` asks for, if it does. The file may
/// have comments, so it is no JSON to us.
fn wanted(file: &Path, package: &str) -> Option<String> {
    let text = read_to_string(file).ok()?;
    let (_, rest) = text.split_once(package)?;
    let (rest, _) = rest.split_once('"')?;
    Some(rest.strip_prefix('@').unwrap_or(NEWEST).to_owned())
}

/// Whoever has the app of 2.0 needs the old one no more, though it may still be there.
fn app(places: &Places) -> Option<Found> {
    let has_blood = |apps: &PathBuf| {
        ["Phux Blood.app", "phux-blood"]
            .iter()
            .any(|name| apps.join(name).exists())
            || id_of(&apps.join("Phux.app")).as_deref() == Some("sh.phux.blood")
    };
    if places.apps.iter().any(has_blood) {
        return None;
    }
    let versions = places.apps.iter().flat_map(|apps| {
        let mac = ["Phux.app", "Phux Rune.app"]
            .map(|name| apps.join(name))
            .map(|app| {
                id_of(&app)
                    .filter(|id| id == "sh.phux.rune")
                    .and_then(|_| version_of(&app))
            });
        let linux = read_to_string(apps.join("phux-rune/phux-rune.release")).ok();
        mac.into_iter().chain([linux]).flatten()
    });
    let mut versions = versions.filter_map(|version| Found::free(&version));
    versions.next()
}

fn version_of(app: &Path) -> Option<String> {
    plist_text(
        &app.join("Contents/Info.plist"),
        "CFBundleShortVersionString",
    )
}

fn id_of(app: &Path) -> Option<String> {
    plist_text(&app.join("Contents/Info.plist"), "CFBundleIdentifier")
}

/// A text in the `Info.plist` of a macOS app, which is XML in ours.
pub(crate) fn plist_text(info: &Path, key: &str) -> Option<String> {
    let plist = read_to_string(info).ok()?;
    let (_, rest) = plist.split_once(&format!("<key>{key}</key>"))?;
    let (_, rest) = rest.split_once("<string>")?;
    let (version, _) = rest.split_once("</string>")?;
    Some(version.to_owned())
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    struct Home(tempfile::TempDir);

    impl Home {
        fn new() -> io::Result<Self> {
            tempfile::tempdir().map(Self)
        }

        fn has(&self, file: &str, text: &str) -> io::Result<()> {
            let file = self.0.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            std::fs::write(file, text)
        }

        fn says(&self) -> Vec<String> {
            let home = self.0.path().to_owned();
            let claude = home.join(".claude");
            let apps = vec![home.join("apps")];
            let all = among(&Places { home, claude, apps });
            all.iter().map(TooOld::line).collect()
        }
    }

    /// As the real programs leave them.
    fn all_at(home: &Home, versions: [&str; 6]) -> io::Result<()> {
        let [claude, grok, pi, omp, opencode, app] = versions;
        home.has(
            ".claude/plugins/installed_plugins.json",
            &format!(r#"{{"plugins":{{"phux@phux":[{{"scope":"user","version":"{claude}"}}]}}}}"#),
        )?;
        home.has(
            ".grok/installed-plugins/registry.json",
            &format!(
                r#"{{"repos":{{"other-1":{{"plugins":{{}}}},"grok-6":{{"plugins":{{"phux":{{"version":"{grok}"}}}}}}}}}}"#
            ),
        )?;
        let package = |version| format!(r#"{{"name":"it","version":"{version}"}}"#);
        home.has(
            ".pi/agent/settings.json",
            r#"{"packages":["npm:@phux/pi"]}"#,
        )?;
        home.has(
            ".pi/agent/npm/node_modules/@phux/pi/package.json",
            &package(pi),
        )?;
        home.has(
            ".omp/plugins/node_modules/@phux/omp/package.json",
            &package(omp),
        )?;
        home.has(
            ".config/opencode/opencode.jsonc",
            "{// mine\n\"plugin\":[\"@phux/opencode\"]}",
        )?;
        let fetched = ".cache/opencode/npm/@phux/opencode@latest";
        let inside = "node_modules/@phux/opencode/package.json";
        home.has(&format!("{fetched}/999/{inside}"), &package("0.1.0"))?;
        home.has(&format!("{fetched}/1000/{inside}"), &package(opencode))?;
        home.has("apps/phux-rune/phux-rune.release", &format!("{app}\n"))
    }

    #[test]
    fn each_that_knows_only_the_old_phux_is_named() -> io::Result<()> {
        let home = Home::new()?;
        assert_eq!(home.says(), Vec::<String>::new());
        all_at(
            &home,
            ["0.9.0", "0.5.6", "0.13.1", "0.9.4", "0.16.4", "0.1.107"],
        )?;
        let said = home.says();
        assert_eq!(said.len(), KNOWN.len(), "{said:?}");
        assert_eq!(
            said[0],
            "the phux plugin of Claude Code 0.9.0 does not work with phux 2.0: \
             `claude plugin update phux@phux`"
        );
        assert!(said[4].contains("OpenCode 0.16.4 "), "{said:?}");
        all_at(
            &home,
            ["0.9.1", "0.5.7", "0.13.2", "0.9.5", "0.16.5", "0.1.108"],
        )?;
        let said = home.says().concat();
        assert!(
            said.starts_with("the old Phux app 0.1.108 does not work with phux 2.0: "),
            "{said}"
        );
        home.has("apps/phux-blood/phux-build", "")?;
        assert_eq!(home.says(), Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_pinned_one_is_said_to_be_pinned() -> io::Result<()> {
        let home = Home::new()?;
        home.has(
            ".config/opencode/opencode.json",
            r#"["@phux/opencode@0.15.4"]"#,
        )?;
        home.has(
            ".cache/opencode/npm/@phux/opencode@0.15.4/1/node_modules/@phux/opencode/package.json",
            r#"{"version":"0.15.4"}"#,
        )?;
        let said = home.says().concat();
        assert!(said.contains("take its version out of "), "{said}");
        assert!(
            said.contains("opencode.json, then `opencode plugin"),
            "{said}"
        );
        Ok(())
    }

    fn info(id: &str, version: &str) -> String {
        format!(
            "<dict><key>CFBundleIdentifier</key>\n\t<string>{id}</string>\n\t\
             <key>CFBundleShortVersionString</key>\n\t<string>{version}</string></dict>"
        )
    }

    #[test]
    fn an_app_of_a_mac_says_its_version() -> io::Result<()> {
        let home = Home::new()?;
        home.has(
            "apps/Phux.app/Contents/Info.plist",
            &info("sh.phux.rune", "0.1.90"),
        )?;
        let said = home.says().concat();
        assert!(
            said.starts_with("the old Phux app 0.1.90 does not"),
            "{said}"
        );
        // Ours has that name now, and so may anybody's.
        for id in ["sh.phux.blood", "org.other"] {
            home.has("apps/Phux.app/Contents/Info.plist", &info(id, "0.1.90"))?;
            assert_eq!(home.says(), Vec::<String>::new());
        }
        Ok(())
    }

    #[test]
    fn what_can_not_be_read_is_not_named() -> io::Result<()> {
        let home = Home::new()?;
        let odd = "\u{1b}[2J";
        all_at(
            &home,
            [odd, "", "1", "1.2", "1.2.3.4", "99999999999999999999.0.0"],
        )?;
        assert_eq!(home.says(), Vec::<String>::new());
        Ok(())
    }
}
