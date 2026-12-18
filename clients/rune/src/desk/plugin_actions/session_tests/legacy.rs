//! Captured legacy declarations and owned cancellation through actual keys/pump.
use super::fixture::{Package, invoke, until, window};
use crate::desk::Desk;

fn package(script: &str) -> Package {
    let package = Package::new(Vec::new());
    let path = package.dir.path().join("phux-plugin.toml");
    let mut manifest = std::fs::read_to_string(&path).unwrap();
    manifest.push_str("\n[[actions]]\nid='legacy'\ntitle='Captured legacy'\ncommand=['/usr/bin/python3','legacy-a.py']\nshortcut='ctrl+alt+l'\n");
    std::fs::write(path, manifest).unwrap();
    std::fs::write(package.dir.path().join("legacy-a.py"), script).unwrap();
    std::fs::write(
        package.dir.path().join("legacy-b.py"),
        "open('B','w').write('wrong replacement')",
    )
    .unwrap();
    package
}
fn run(rt: &mut rune::Runtime<Desk>) {
    rt.key(rune::KeyEvent {
        key: rune::Key::Command('l'),
        mods: rune::Mods {
            ctrl: true,
            alt: true,
            ..Default::default()
        },
    });
    rt.frame(0.016);
}
fn idle(d: &Desk) -> bool {
    d.plugins.actions.running.is_none() && d.plugins.actions.retired.is_empty()
}
fn running(pid: &str) -> bool {
    assert!(pid.trim().parse::<u32>().unwrap() > 1);
    let status = std::process::Command::new("/bin/ps")
        .args(["-p", pid.trim(), "-o", "stat="])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&status.stdout);
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

#[test]
fn native_legacy_rejected_command_and_disable_keep_actual_admitted_a() {
    for disabled in [false, true] {
        let package = package(
            "import os,time\nwhile not os.path.exists('release'): time.sleep(.01)\nopen('A','w').write('captured declaration')",
        );
        let (_, mut rt) = window();
        package.install(&mut rt);
        rt.state.plugins.actions.log = package.dir.path().join("runs.log");
        let manifest = package.dir.path().join("phux-plugin.toml");
        let changed = std::fs::read_to_string(&manifest)
            .unwrap()
            .replace("legacy-a.py", "legacy-b.py");
        std::fs::write(manifest, changed).unwrap();
        let config = package.dir.path().join("config.toml");
        std::fs::write(&config, format!("[[plugins]]\nmanifest='phux-plugin.toml'\nenabled={}\n[[plugins]]\nmanifest='missing.toml'\n", !disabled)).unwrap();
        let candidate = crate::features::plugins::catalog::Loaded::read(&config, 2).unwrap();
        assert!(candidate.snapshot.has_errors());
        rt.update(|d, _| {
            d.install_action_catalog(Ok(candidate));
        });
        run(&mut rt);
        assert!(
            rt.state.plugins.actions.running.is_some(),
            "{:?}",
            rt.state.notice
        );
        std::fs::write(package.dir.path().join("release"), "go").unwrap();
        until(&mut rt, idle);
        assert!(package.dir.path().join("A").is_file());
        assert!(!package.dir.path().join("B").exists());
        assert_eq!(
            rt.state
                .plugins
                .actions
                .snapshot
                .as_ref()
                .unwrap()
                .generation,
            1
        );
    }
}

#[test]
fn native_legacy_scope_retirement_cancels_owned_leader_and_descendant() {
    for cause in ["disconnect", "route", "disable"] {
        let package = package(
            "import os,time\npid=os.fork()\nif pid==0:\n open('child.pid','w').write(str(os.getpid()))\n while True: time.sleep(.02)\nopen('leader.pid','w').write(str(os.getpid()))\nwhile True: time.sleep(.02)\n",
        );
        let (client, mut rt) = window();
        package.install(&mut rt);
        rt.state.plugins.actions.log = package.dir.path().join("runs.log");
        run(&mut rt);
        until(&mut rt, |_| {
            ["child.pid", "leader.pid"].iter().all(|name| {
                std::fs::read_to_string(package.dir.path().join(name))
                    .is_ok_and(|pid| pid.trim().parse::<u32>().is_ok())
            })
        });
        let pids = ["child.pid", "leader.pid"]
            .map(|name| std::fs::read_to_string(package.dir.path().join(name)).unwrap());
        match cause {
            "disconnect" => client.with_control(|control| control.connection_lost(None)),
            "route" => rt.state.machines.current = Some("different-route".into()),
            "disable" => {
                let config = package.dir.path().join("config.toml");
                std::fs::write(
                    &config,
                    "[[plugins]]\nmanifest='phux-plugin.toml'\nenabled=false\n",
                )
                .unwrap();
                let loaded = crate::features::plugins::catalog::Loaded::read(&config, 2).unwrap();
                assert!(!loaded.snapshot.has_errors());
                rt.update(|d, _| {
                    d.install_action_catalog(Ok(loaded));
                });
            }
            _ => unreachable!(),
        }
        until(&mut rt, idle);
        for pid in pids {
            assert!(
                !running(&pid),
                "owned process {pid} remained running after {cause}"
            );
        }
    }
}

#[test]
fn native_window_drop_cancels_legacy_while_original_client_survives() {
    let package = package(
        "import os,time\nopen('leader.pid','w').write(str(os.getpid()))\nwhile True: time.sleep(.02)\n",
    );
    let (client, mut rt) = window();
    package.install(&mut rt);
    rt.state.plugins.actions.log = package.dir.path().join("runs.log");
    run(&mut rt);
    let path = package.dir.path().join("leader.pid");
    until(&mut rt, |_| {
        std::fs::read_to_string(&path).is_ok_and(|p| p.trim().parse::<u32>().is_ok())
    });
    let pid = std::fs::read_to_string(path).unwrap();
    assert!(running(&pid));
    drop(rt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let logged = || {
        std::fs::read_to_string(package.dir.path().join("runs.log"))
            .is_ok_and(|log| log.contains("legacy"))
    };
    while (running(&pid) || !logged()) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !running(&pid),
        "window close left its owned legacy child running"
    );
    assert_eq!(
        client.status(),
        phux_client_runtime::control::Status::Attached
    );
    assert!(
        std::fs::read_to_string(package.dir.path().join("runs.log"))
            .unwrap()
            .contains("legacy")
    );
}

#[test]
fn native_legacy_blocks_second_action_without_losing_owned_job() {
    let package = package(
        "import os,time\nwhile not os.path.exists('release'): time.sleep(.01)\nopen('A','w').write('one owner')",
    );
    let (_, mut rt) = window();
    package.install(&mut rt);
    rt.state.plugins.actions.log = package.dir.path().join("runs.log");
    run(&mut rt);
    invoke(&mut rt);
    rt.frame(0.016);
    assert!(
        rt.state
            .notice
            .as_ref()
            .unwrap()
            .text
            .contains("already running")
    );
    assert!(rt.state.plugins.actions.running.is_some());
    assert!(rt.state.plugins.dialogue.is_none());
    std::fs::write(package.dir.path().join("release"), "go").unwrap();
    until(&mut rt, idle);
    assert!(package.dir.path().join("A").is_file());
}
