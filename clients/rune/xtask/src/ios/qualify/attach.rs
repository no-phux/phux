//! A photo and two videos, attached as a person does it: the paperclip, the
//! system's menu and its photo picker. And the settings, shown to an agent. Those run in other processes, which
//! only an `XCUITest` can touch. What comes of it is read on the server.
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, ensure};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use super::lane::{Lane, STEP_SECS, strings, text, wait_until};
use super::reports::SESSION;

/// The Xcode project, as `xcodebuild` wants it on disk.
const PROJECT: [(&str, &str); 3] = [
    (
        "AttachTests.swift",
        include_str!("../../../../ios/UITests/AttachTests.swift"),
    ),
    (
        "Attach.xcodeproj/project.pbxproj",
        include_str!("../../../../ios/UITests/Attach.xcodeproj/project.pbxproj"),
    ),
    (
        "Attach.xcodeproj/xcshareddata/xcschemes/Attach.xcscheme",
        include_str!(
            "../../../../ios/UITests/Attach.xcodeproj/xcshareddata/xcschemes/Attach.xcscheme"
        ),
    ),
];

impl Lane {
    /// The app opens once more, now as it does for a person.
    pub(super) fn attach(&mut self) -> Result<()> {
        self.finish_connection_diagnostics()?;
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        self.simctl_with(&["terminate", &udid, &bundle], 60, 1)?;
        self.preserve_connection_diagnostics(Some(&["resume-"]), true)?;
        let (photo, video) = (self.photo()?, self.video()?);
        let large = self.large(&video)?;
        let all = [&photo, &video, &large].map(|path| text(path));
        self.simctl_with(&["addmedia", &udid, &all[0], &all[1], &all[2]], 120, 1)?;
        self.labs()?;
        self.pick()?;
        self.shown()?;
        self.typed()
    }

    /// Show Agent is there for whoever turned it on.
    fn labs(&self) -> Result<()> {
        let documents = self.documents()?;
        let home = documents.parent().context("no app container")?;
        let folder = home.join(".config/phux");
        fs::create_dir_all(&folder)?;
        let mut file = fs::File::options()
            .create(true)
            .append(true)
            .open(folder.join("config.toml"))?;
        Ok(file.write_all(b"\n[labs]\nshow-agent = true\n")?)
    }

    /// Keeps what Show Agent brought to the server, for whoever looks at the run.
    fn shown(&self) -> Result<()> {
        let kept = self.out.join("show-agent");
        fs::create_dir_all(&kept)?;
        let mut folders = vec![self.scratch.join("data")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let named = path.extension().is_some_and(|e| e == "md" || e == "jpg");
                if named && path.components().any(|part| part.as_os_str() == "uploads") {
                    fs::copy(&path, kept.join(path.file_name().context("no name")?))?;
                }
            }
        }
        Ok(())
    }

    /// As an iPhone's camera writes one.
    fn photo(&mut self) -> Result<PathBuf> {
        let (udid, path) = (self.owned()?, self.scratch.join("photo.heic"));
        let shot = text(&self.scratch.join("photo.png"));
        self.simctl_with(&["io", &udid, "screenshot", &shot], STEP_SECS, 1)?;
        let line = [
            "/usr/bin/sips",
            "-s",
            "format",
            "heic",
            &shot,
            "--out",
            &text(&path),
        ];
        self.run(&strings(line), 60, None)?;
        Ok(path)
    }

    /// A few seconds of the simulator's own screen.
    fn video(&mut self) -> Result<PathBuf> {
        let (udid, path) = (self.owned()?, self.scratch.join("video.mov"));
        let mut film = Command::new(super::lane::XCRUN);
        film.args(["simctl", "io", &udid, "recordVideo", "--codec=h264"]);
        film.arg(&path).env_clear().envs(&self.env);
        film.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut film = film.spawn().context("cannot film the simulator")?;
        self.host.clock.sleep(3.0);
        // Only a screen that changes has frames.
        let moved = self.simctl_with(&["launch", &udid, "com.apple.Preferences"], 60, 1);
        self.host.clock.sleep(3.0);
        // It ends the file when it is interrupted.
        kill(Pid::from_raw(i32::try_from(film.id())?), Signal::SIGINT)?;
        if wait_until(&mut film, STEP_SECS)?.is_none() {
            film.kill()?;
            film.wait()?;
        }
        moved?;
        let long = fs::metadata(&path).context("no film of the simulator")?;
        ensure!(long.len() > 0, "the film of the simulator is empty");
        Ok(path)
    }

    /// The same film with room in it that no player reads: more than the app
    /// may send, as a minute from an iPhone's camera is.
    fn large(&self, film: &Path) -> Result<PathBuf> {
        const ROOM: u32 = 50 * 1024 * 1024;
        let path = self.scratch.join("large.mov");
        let mut all = fs::read(film)?;
        all.extend(ROOM.to_be_bytes());
        all.extend(b"free");
        all.resize(all.len() + ROOM as usize - 8, 0);
        fs::write(&path, all)?;
        Ok(path)
    }

    fn pick(&mut self) -> Result<()> {
        let folder = self.scratch.join("attach");
        for (name, what) in PROJECT {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().context("no folder")?)?;
            fs::write(path, what)?;
        }
        let mut env = self.env.clone();
        for (name, value) in [
            ("APP", self.bundle_id.clone()),
            ("SESSION", SESSION.to_owned()),
            ("DATA", text(&self.scratch.join("data"))),
        ] {
            env.insert(format!("TEST_RUNNER_ATTACH_{name}").into(), value.into());
        }
        let udid = self.owned()?.to_uppercase();
        let line = [
            "/usr/bin/xcodebuild",
            "test",
            "-project",
            &text(&folder.join("Attach.xcodeproj")),
            "-scheme",
            "Attach",
            "-destination",
            &format!("platform=iOS Simulator,id={udid}"),
            "-derivedDataPath",
            &text(&folder.join("derived")),
            "-resultBundlePath",
            &text(&self.out.join("attach.xcresult")),
        ];
        self.run(&strings(line), 900, Some(&env)).map(drop)
    }

    /// The places of all that was attached and shown are in a pane, where the shell waits for the rest.
    fn typed(&mut self) -> Result<()> {
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("phux2.sock"));
        let env = self.server_env.clone();
        // A narrow pane breaks a long path.
        let list = strings([&phux, "--socket", &socket, "snapshot", SESSION]);
        let screen: String = self
            .run(&list, STEP_SECS, Some(&env))?
            .split_whitespace()
            .collect();
        let places = screen.matches("phux-upload-").count();
        // Three files, and at least an overview, notes and a picture.
        ensure!(places >= 6, "{places} of 6 places were typed into the pane");
        Ok(())
    }
}
