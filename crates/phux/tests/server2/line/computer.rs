//! [`Computer`]: a person's computer, and the phux on it.

use std::error::Error;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::cli::Said;
use crate::common::PtyAttach;
use crate::server::{built, until};

type Tested = Result<(), Box<dyn Error>>;

/// A computer on which nothing of phux was there yet.
pub struct Computer {
    pub home: tempfile::TempDir,
    /// Its phux.
    pub program: PathBuf,
}

impl Computer {
    pub fn new() -> Result<Self, Box<dyn Error>> {
        Self::with(built("phux").into())
    }

    pub fn with(program: PathBuf) -> Result<Self, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        std::fs::create_dir(home.path().join("run"))?;
        // Not the shell of whoever runs this, which may ask something first.
        crate::person::configure(home.path(), "[defaults]\nshell = \"/bin/sh\"\n")?;
        Ok(Self { home, program })
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let home = self.home.path();
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .env("HOME", home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .env("PHUX_SOCKET", self.socket())
            .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
            .env("SHELL", "/bin/sh")
            .current_dir(home)
            .stdin(Stdio::null())
            .args(args);
        command
    }

    /// The phux of a person who has not updated: a released 1.x, on the socket
    /// that it has here.
    pub fn in_1x(&self, args: &[&str]) -> Command {
        self.runs_1x(&self.program_1x().unwrap(), args)
    }

    /// On a Mac it is where phux keeps its versions, or this one would not
    /// start it.
    fn program_1x(&self) -> Result<PathBuf, Box<dyn Error + Send + Sync>> {
        let program = phux_old_server::program()?;
        if !cfg!(target_os = "macos") {
            return Ok(program);
        }
        let version = "Library/Application Support/sh.phux/Server/Versions/v0";
        let folder = self
            .home
            .path()
            .join(version)
            .join("phux Server.app/Contents/MacOS");
        let kept = folder.join("phux");
        if !kept.exists() {
            std::fs::create_dir_all(folder)?;
            std::fs::copy(program, &kept)?;
        }
        Ok(kept)
    }

    fn runs_1x(&self, program: &Path, args: &[&str]) -> Command {
        let mut old = Command::new(program);
        let environment = self.command(&[]);
        let set = environment
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?)));
        old.env_clear()
            .envs(set)
            .env("PHUX_SOCKET", self.old())
            // Where this phux, a dev build, looks for what it left.
            .env("PHUX_PROFILE", "dev")
            // Else it takes fixed ports, which are others'.
            .env("PHUX_NO_AUTO_LISTEN", "1")
            .env("PHUX_NO_UPDATE_CHECK", "1")
            .current_dir(self.home.path())
            .stdin(Stdio::null())
            .args(args);
        old
    }

    /// `phux ARGS` of whoever has the server on `socket`.
    pub fn command_at(&self, socket: &Path, args: &[&str]) -> Command {
        if socket == self.old() {
            return self.in_1x(args);
        }
        let mut command = self.command(args);
        command.env("PHUX_SOCKET", socket);
        command
    }

    pub fn starts_1x(&self) -> Tested {
        let started = self.in_1x(&["server", "--ensure", "--no-seed"]).output()?;
        assert!(started.status.success(), "{started:?}");
        Ok(())
    }

    pub fn phux(&self, args: &[&str]) -> Result<Said, Box<dyn Error>> {
        let output = self.command(args).output()?;
        Ok(Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout)?,
            err: String::from_utf8(output.stderr)?,
        })
    }

    /// Its person does this at a terminal.
    pub fn at_a_terminal(&self, verb: &str, args: &[&str]) -> PtyAttach {
        self.at_a_terminal_with(&[], verb, args)
    }

    pub fn at_a_terminal_with(&self, env: &[(&str, &str)], verb: &str, args: &[&str]) -> PtyAttach {
        PtyAttach::start_client(verb, args, (100, 24), |_, command| {
            if self.program.as_os_str() != built("phux") {
                command.get_argv_mut()[0] = self.program.clone().into();
                // The one that it carries.
                command.env("PHUX_BLOOD_TUI", "");
            }
            for (name, value) in self.command(&[]).get_envs() {
                command.env(name, value.unwrap_or_default());
            }
            command.env("XDG_CONFIG_HOME", self.home.path().join(".config"));
            for (name, value) in env {
                command.env(name, value);
            }
            command.cwd(self.home.path());
        })
    }

    /// Start one, which is there when this returns.
    pub fn starts(&self, args: &[&str]) -> Result<Child, Box<dyn Error>> {
        let mut command = self.command(&[&["server"], args].concat());
        let child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        until("a server", || UnixStream::connect(self.socket()).ok());
        Ok(child)
    }

    pub fn stops(&self) -> Tested {
        let said = self.phux(&["server", "stop", "--yes"])?;
        assert_eq!(said.code, Some(0), "{said:?}");
        Ok(())
    }

    pub fn does(&self, args: &[&str]) -> Tested {
        let said = self.phux(args)?;
        assert_eq!(said.code, Some(0), "{said:?}");
        Ok(())
    }

    /// Of this phux, which is a dev build.
    pub fn socket(&self) -> PathBuf {
        self.home.path().join("run/phux-dev/phux2.sock")
    }

    /// The one that a 1.x server has.
    pub fn old(&self) -> PathBuf {
        self.socket().with_file_name("phux.sock")
    }

    pub fn blocks(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let listed = self.phux(&["ls", "--json"])?.json();
        let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
        Ok(blocks.iter().map(|block| block["id"].to_string()).collect())
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for socket in [self.socket(), self.old()] {
            if socket.exists() {
                let stop = ["server", "stop", "--yes"];
                drop(self.command(&stop).env("PHUX_SOCKET", socket).output());
            }
        }
    }
}
