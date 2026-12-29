use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};

use tempfile::{TempDir, tempdir};

use super::*;

const SECRET: &str = "hunter2";

/// A file that says where a service listens, of a process that is there.
fn written(url: &str, pid: u32) -> (TempDir, Service) {
    let dir = tempdir().unwrap();
    let file = dir.path().join("service.json");
    let text = format!(r#"{{"url":"{url}","pid":{pid},"password":"{SECRET}"}}"#);
    fs::write(&file, text).unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
    (dir, Service::at(file))
}

fn failed(service: &Service) -> Option<NotFound> {
    service.find().err()
}

#[test]
fn a_service_is_found_by_its_file() {
    let (_dir, service) = written("http://127.0.0.1:4096", std::process::id());
    let found = service.find().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found.addresses, ["127.0.0.1:4096".parse().unwrap()]);
    assert_eq!(found.host, "127.0.0.1:4096");
    let lets_in = found.lets_in.unwrap();
    assert_eq!(lets_in, "Basic b3BlbmNvZGU6aHVudGVyMg==");
    assert!(!format!("{lets_in:?} {service:?}").contains("Ovb"));
    assert_eq!(format!("{lets_in:?}"), "Sensitive");

    let (_dir, service) = written("http://localhost:1/", std::process::id());
    let found = service.find().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found.addresses.len(), 2);
    let (_dir, service) = written("http://[::1]:1", std::process::id());
    let found = service.find().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found.addresses, ["[::1]:1".parse().unwrap()]);
}

#[test]
fn a_file_that_others_can_write_is_not_believed() {
    let (dir, service) = written("http://127.0.0.1:1", std::process::id());
    let file = dir.path().join("service.json");
    for mode in [0o620, 0o602] {
        fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        assert_eq!(failed(&service), Some(NotFound::Unsafe));
    }
    fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
    fs::write(&file, vec![b' '; 70_000]).unwrap();
    assert_eq!(failed(&service), Some(NotFound::Unreadable));
    fs::write(&file, "[]").unwrap();
    assert_eq!(failed(&service), Some(NotFound::Unreadable));
    fs::remove_file(&file).unwrap();
    assert_eq!(failed(&service), Some(NotFound::Down));
    fs::create_dir(&file).unwrap();
    assert_eq!(failed(&service), Some(NotFound::Unsafe));
}

#[test]
fn a_password_goes_nowhere_else() {
    let me = std::process::id();
    for url in [
        "http://10.0.0.1:1",
        "https://127.0.0.1:1",
        "http://127.0.0.1@x:1",
    ] {
        let (_dir, service) = written(url, me);
        assert_eq!(failed(&service), Some(NotFound::Elsewhere), "{url}");
    }
    let mut over = Command::new("true").spawn().unwrap();
    let pid = over.id();
    over.wait().unwrap();
    let (_dir, service) = written("http://127.0.0.1:1", pid);
    assert_eq!(failed(&service), Some(NotFound::Down));
}

/// A program that is called so, in front of a terminal of its own.
struct Running(Child);

impl Running {
    fn new(called: &str, args: &[&str], home: Option<&str>) -> Self {
        let mut command = Command::new("/bin/sh");
        command
            .arg0(called)
            .args(["-c", "echo; read x; :", "sh"])
            .args(args);
        command.env_clear().envs(home.map(|home| ("HOME", home)));
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.process_group(0).spawn().unwrap();
        // Until it runs, the system does not know what it is called.
        let mut line = [0];
        child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut line)
            .unwrap();
        Self(child)
    }

    fn leader(&self) -> i32 {
        self.0.id().try_into().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_program_in_front_says_which_service() {
    let agent = Running::new("/bin/opencode", &[], Some("/home/her"));
    let of = |provider: &str, agent: &Running| Service::of(provider, agent.leader());
    let service = of("opencode", &agent).unwrap();
    let file = PathBuf::from("/home/her/.local/state/opencode/service.json");
    assert_eq!(service.files, [file]);
    assert_eq!(of("opencode", &agent), Ok(service.clone()));
    assert_eq!(of("claude", &agent), Err(NoService::NoApi));

    let another = Running::new("opencode", &[], Some("/home/her"));
    assert_ne!(of("opencode", &another), Ok(service));
    let alone = Running::new("opencode", &["--standalone"], Some("/home/her"));
    assert_eq!(of("opencode", &alone), Err(NoService::Private));
    let far = Running::new("opencode", &["--server=http://x"], Some("/home/her"));
    assert_eq!(of("opencode", &far), Err(NoService::Private));
    let shell = Running::new("sh", &["opencode"], Some("/home/her"));
    assert_eq!(of("opencode", &shell), Err(NoService::NotInFront));
    let homeless = Running::new("opencode", &[], None);
    assert_eq!(of("opencode", &homeless), Err(NoService::NotInFront));
    assert_eq!(Service::of("opencode", -1), Err(NoService::NotInFront));
}
