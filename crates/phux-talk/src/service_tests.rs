use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};

use tempfile::{TempDir, tempdir};

use super::*;
use crate::Tested;

const SECRET: &str = "hunter2";

/// A file that says where a service listens, of a process that is there.
fn written(url: &str, pid: u32) -> Tested<(TempDir, Service)> {
    let dir = tempdir()?;
    let file = dir.path().join("service.json");
    let text = format!(r#"{{"url":"{url}","pid":{pid},"password":"{SECRET}"}}"#);
    fs::write(&file, text)?;
    fs::set_permissions(&file, Permissions::from_mode(0o600))?;
    let service = Service::at(file).ok_or("no rules")?;
    Ok((dir, service))
}

fn failed(service: &Service) -> Option<NotFound> {
    service.find().err()
}

#[test]
fn a_service_is_found_by_its_file() -> Tested {
    let (_dir, service) = written("http://127.0.0.1:4096", std::process::id())?;
    let found = service.find()?;
    assert_eq!(found.addresses, ["127.0.0.1:4096".parse()?]);
    assert_eq!(found.host, "127.0.0.1:4096");
    let lets_in = found.lets_in.ok_or("no password")?;
    assert_eq!(lets_in, "Basic b3BlbmNvZGU6aHVudGVyMg==");
    assert!(!format!("{lets_in:?} {service:?}").contains("Ovb"));
    assert_eq!(format!("{lets_in:?}"), "Sensitive");

    let (_dir, service) = written("http://localhost:1/", std::process::id())?;
    let found = service.find()?;
    assert_eq!(found.addresses.len(), 2);
    let (_dir, service) = written("http://[::1]:1", std::process::id())?;
    let found = service.find()?;
    assert_eq!(found.addresses, ["[::1]:1".parse()?]);
    Ok(())
}

#[test]
fn a_file_that_others_can_write_is_not_believed() -> Tested {
    let (dir, service) = written("http://127.0.0.1:1", std::process::id())?;
    let file = dir.path().join("service.json");
    for mode in [0o620, 0o602] {
        fs::set_permissions(&file, Permissions::from_mode(mode))?;
        assert_eq!(failed(&service), Some(NotFound::Unsafe));
    }
    fs::set_permissions(&file, Permissions::from_mode(0o600))?;
    fs::write(&file, vec![b' '; 70_000])?;
    assert_eq!(failed(&service), Some(NotFound::Unreadable));
    fs::write(&file, "[]")?;
    assert_eq!(failed(&service), Some(NotFound::Unreadable));
    fs::remove_file(&file)?;
    assert_eq!(failed(&service), Some(NotFound::Down));
    fs::create_dir(&file)?;
    assert_eq!(failed(&service), Some(NotFound::Unsafe));
    Ok(())
}

#[test]
fn a_password_goes_nowhere_else() -> Tested {
    let me = std::process::id();
    for url in [
        "http://10.0.0.1:1",
        "https://127.0.0.1:1",
        "http://127.0.0.1@x:1",
    ] {
        let (_dir, service) = written(url, me)?;
        assert_eq!(failed(&service), Some(NotFound::Elsewhere), "{url}");
    }
    let mut over = Command::new("true").spawn()?;
    let pid = over.id();
    over.wait()?;
    let (_dir, service) = written("http://127.0.0.1:1", pid)?;
    assert_eq!(failed(&service), Some(NotFound::Down));
    Ok(())
}

/// Says to [`stands_in_for_a_program`] that it is one.
const STANDS_IN: &str = "TALK_TEST_STANDS_IN";

/// What [`Running`] runs: it says something, and waits for its end.
#[test]
fn stands_in_for_a_program() -> Tested {
    if std::env::var_os(STANDS_IN).is_some() {
        std::io::stdin().read_to_end(&mut Vec::new())?;
    }
    Ok(())
}

/// A program that is called so, in front of a terminal of its own.
///
/// It is this one again. macOS tells nobody the environment of a program that
/// came with it, so `/bin/sh` can't stand in for an agent.
struct Running(Child);

impl Running {
    fn new(called: &str, args: &[&str], home: Option<&str>) -> Tested<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        // After the `--` each is one more name of a test, and there is none.
        let stands_in = ["--exact", "service::tests::stands_in_for_a_program", "--"];
        command.arg0(called).args(stands_in).args(args);
        command.env_clear().env(STANDS_IN, "");
        command.envs(home.map(|home| ("HOME", home)));
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.process_group(0).spawn()?;
        // Until it runs, the system does not know what it is called.
        let mut line = [0];
        let printed = child.stdout.as_mut().ok_or("no pipe")?;
        printed.read_exact(&mut line)?;
        Ok(Self(child))
    }

    /// The service of the agent in front, or why there is none.
    fn service(&self, provider: &str) -> Tested<Result<Service, NoService>> {
        Ok(Service::of(provider, self.0.id().try_into()?))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_program_in_front_says_which_service() -> Tested {
    let agent = Running::new("/bin/opencode", &[], Some("/home/her"))?;
    let service = agent.service("opencode")??;
    let file = PathBuf::from("/home/her/.local/state/opencode/service.json");
    assert_eq!(service.files, [file]);
    assert_eq!(agent.service("opencode")?, Ok(service.clone()));
    assert_eq!(agent.service("claude")?, Err(NoService::NoApi));

    let another = Running::new("opencode", &[], Some("/home/her"))?;
    assert_ne!(another.service("opencode")?, Ok(service));
    let alone = Running::new("opencode", &["--standalone"], Some("/home/her"))?;
    assert_eq!(alone.service("opencode")?, Err(NoService::Private));
    let far = Running::new("opencode", &["--server=http://x"], Some("/home/her"))?;
    assert_eq!(far.service("opencode")?, Err(NoService::Private));
    let shell = Running::new("sh", &["opencode"], Some("/home/her"))?;
    assert_eq!(shell.service("opencode")?, Err(NoService::NotInFront));
    let homeless = Running::new("opencode", &[], None)?;
    assert_eq!(homeless.service("opencode")?, Err(NoService::NotInFront));
    assert_eq!(Service::of("opencode", -1), Err(NoService::NotInFront));
    Ok(())
}
