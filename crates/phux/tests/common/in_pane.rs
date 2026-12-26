//! Commands run by a pane's own shell. Setting `PHUX_TERMINAL_ID` on a
//! child of the test does not put it in a pane: phux checks.
#![allow(clippy::unwrap_used, reason = "test harness")]

use std::path::{Path, PathBuf};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(40);

/// A directory a pane takes shell commands from, one at a time.
pub struct InPane {
    dir: tempfile::TempDir,
    asked: std::cell::Cell<u32>,
}

/// What a recorded command left behind.
#[derive(Debug)]
pub struct Recorded {
    pub status: i32,
    pub out: String,
    pub err: String,
}

impl Recorded {
    pub fn json(&self) -> serde_json::Value {
        assert_eq!(self.status, 0, "stderr: {}", self.err);
        serde_json::from_str(&self.out).unwrap_or_else(|err| panic!("{err}: {self:?}"))
    }
}

impl InPane {
    pub fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("phux-in-pane-")
            .tempdir_in("/tmp")
            .unwrap();
        let root = dir.path().display();
        super::write_executable(
            dir.path().join("record"),
            format!(
                "#!/bin/sh\n\
                 out='{root}'/$1; shift\n\
                 \"$@\" >\"$out.out\" 2>\"$out.err\"\n\
                 echo $? >\"$out.tmp\"; mv \"$out.tmp\" \"$out.status\"\n"
            ),
        );
        std::fs::write(
            dir.path().join("serve"),
            format!(
                "d='{root}'\n\
                 while [ -d \"$d\" ]; do\n\
                 if [ -e \"$d/next\" ]; then\n\
                 mv \"$d/next\" \"$d/now\"\n\
                 \"$d/record\" \"$(head -n1 \"$d/now\" | cut -c2-)\" /bin/sh \"$d/now\"\n\
                 fi\n\
                 sleep 0.05\n\
                 done\n"
            ),
        )
        .unwrap();
        Self {
            dir,
            asked: std::cell::Cell::new(0),
        }
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// The argv of a pane that serves [`Self::run`].
    pub fn argv(&self) -> [String; 2] {
        let serve = self.dir().join("serve");
        ["/bin/sh".to_owned(), serve.display().to_string()]
    }

    /// The shell line that serves [`Self::run`] from a pane's own script.
    pub fn source(&self) -> String {
        format!(". '{}'", self.dir().join("serve").display())
    }

    /// `record NAME CMD...`, for a command that outlives [`Self::run`]:
    /// [`Self::recorded`] waits for it.
    pub fn record(&self) -> PathBuf {
        self.dir().join("record")
    }

    /// Run `script` in the pane and wait for it.
    pub fn run(&self, script: &str) -> Recorded {
        let name = self.name();
        let draft = self.dir().join("draft");
        std::fs::write(&draft, format!("#{name}\n{script}\n")).unwrap();
        std::fs::rename(draft, self.dir().join("next")).unwrap();
        self.recorded(&name)
    }

    /// Run all of `scripts` in the pane side by side and wait for them.
    pub fn run_together(&self, scripts: &[String]) -> Vec<Recorded> {
        let names: Vec<_> = scripts.iter().map(|_| self.name()).collect();
        let start = |(name, script): (&String, &String)| {
            let file = self.dir().join(format!("{name}.sh"));
            std::fs::write(&file, script).unwrap();
            let (record, file) = (self.record(), file.display());
            format!("'{}' {name} /bin/sh '{file}' &\n", record.display())
        };
        let all: String = names.iter().zip(scripts).map(start).collect();
        self.run(&(all + "wait"));
        names.iter().map(|name| self.recorded(name)).collect()
    }

    fn name(&self) -> String {
        let turn = self.asked.get();
        self.asked.set(turn + 1);
        format!("run-{turn}")
    }

    /// The shell line that runs the test's `phux` with `args`.
    pub fn line(args: &[&str]) -> String {
        let quoted: Vec<_> = args.iter().map(|arg| format!("'{arg}'")).collect();
        format!("'{}' {}", crate::runner::phux_bin(), quoted.join(" "))
    }

    /// Run the test's `phux` with `args` in the pane.
    pub fn phux(&self, args: &[&str]) -> Recorded {
        self.run(&Self::line(args))
    }

    pub fn recorded(&self, name: &str) -> Recorded {
        let read = |kind: &str| std::fs::read_to_string(self.dir().join(format!("{name}.{kind}")));
        assert!(
            super::eventually(DEADLINE, || read("status").is_ok()),
            "{name} never finished"
        );
        Recorded {
            status: read("status").unwrap().trim().parse().unwrap(),
            out: read("out").unwrap(),
            err: read("err").unwrap(),
        }
    }
}
