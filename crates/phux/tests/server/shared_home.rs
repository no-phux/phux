//! Two computers with one home, as in a cluster: each has its own runtime
//! directory and its own name.

use std::error::Error;

use tempfile::TempDir;

use crate::cli::Said;
use crate::line::Computer;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

struct One<'a> {
    name: &'static str,
    home: &'a Computer,
    run: TempDir,
}

impl One<'_> {
    fn phux(&self, args: &[&str]) -> Tested<Said> {
        let output = self
            .home
            .command(args)
            .env("PHUX_SOCKET", self.run.path().join("phux-dev/phux2.sock"))
            .env("XDG_RUNTIME_DIR", self.run.path())
            .env("PHUX_TEST_MACHINE_ID", self.name)
            .output()?;
        Ok(Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout)?,
            err: String::from_utf8(output.stderr)?,
        })
    }

    fn sessions(&self) -> Tested<Vec<String>> {
        let listed = self.phux(&["ls", "--json"])?.json();
        let all = listed["sessions"].as_array().ok_or("no sessions")?;
        let names = all
            .iter()
            .map(|one| one["name"].as_str().unwrap_or_default());
        // The one every server has.
        let names = names.filter(|name| *name != "intake");
        Ok(names.map(str::to_owned).collect())
    }
}

impl Drop for One<'_> {
    fn drop(&mut self) {
        drop(self.phux(&["server", "stop", "--yes"]));
    }
}

/// Two servers in one store would ruin it.
#[test]
fn each_computer_keeps_its_own() -> Tested {
    let home = Computer::new()?;
    let one = |name| -> Tested<One<'_>> {
        let run = tempfile::tempdir()?;
        Ok(One {
            name,
            home: &home,
            run,
        })
    };
    let both = [one("alpha")?, one("beta")?];
    for one in &both {
        one.phux(&["server", "--ensure", "--no-seed"])?.ok();
        one.phux(&["new", "--json", "-s", one.name])?.ok();
    }
    for one in &both {
        assert_eq!(one.sessions()?, [one.name]);
        one.phux(&["server", "restart"])?.ok();
        assert_eq!(one.sessions()?, [one.name]);
    }
    let said = both[1].phux(&["doctor", "--json"])?;
    assert!(said.out.contains("belongs to machine alpha"), "{said:?}");
    Ok(())
}
