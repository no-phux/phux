use super::*;

fn named(line: &str) -> Named {
    let words: Vec<_> = line.split(' ').map(OsString::from).collect();
    Named::by(&words)
}

#[test]
fn a_line_names_a_socket_a_computer_and_a_command() {
    let at = |verb: &str| Named {
        verb: Some(verb.to_owned()),
        socket: Some("/s".into()),
        a_computer: false,
    };
    assert_eq!(named("perf --json --socket /s"), at("perf"));
    assert_eq!(named("--socket=/s --color never perf x"), at("perf"));
    assert!(named("perf --remote box").a_computer);
    assert!(named("--remote=box").a_computer);
    let keys = named("send-keys @1 -- --socket /s --remote box");
    assert_eq!(keys.socket, None);
    assert!(!keys.a_computer);
}

/// One line for each command, and whether it stays here.
const LINES: &str = "\
a
agent list
agent-pipe box
agent-stats-worker
host-stats-worker
api describe
approvals
approve 1
archive export
ask @1 what
attach work
audit verify
bootstrap
channel
chat read x
claim list
clipboard copy
completion zsh
config show
cp a b:c
creator run a
credentials ls
deny 1
detach
doctor
download @1 a
fleet keygen --key k
forward 80
gen-reference-docs
git status @1
give @1
host ls
host-pipe box
keeper
insert-pane @1 @2
kill @1
launch codex
lock @1
logs
ls
lua check
mail read
man
mcp
migrate
mission
mv @1 @2
new work
notify hello
notify-mode @1 off
omarchy keys
on exit -- ls
open-url http://a
organize
pair ls
pane link
paste hello
perf
pick
play demo
plugin validate
policy show
preview-upgrade
process ls
project trust
rec demo
relaunch @1
relay run --listen 127.0.0.1:1
rename @1 a
reopen
report
resize @1 80x24
resource show @1
restore work
rm work
run @1 -- ls
runtime-info
search a
seen @1
send-keys @1 a
server
service status
share ls notes
show a.md
signal @1 int
skill
slot next
snapshot @1
spawn
status
stdio-bridge
swap-pane @1 @2
tag ls work
take @1 --ttl 5m
target-pipe box
terminal ls
terminfo setup
theme list
unlock @1
update
upgrade
upload @1 a
version
wait @1
watch
web
whoami
workload authority --init
worktree list";

#[test]
fn a_command_that_stays_here_does_so_unread_too() {
    let mut seen = std::collections::BTreeSet::new();
    let mut wrong = Vec::new();
    for line in LINES.lines() {
        let verb = named(line).verb.unwrap();
        let stays = OURS.contains(&verb.as_str());
        match crate::parse_cli(format!("phux {line}").split_whitespace()) {
            Ok(cli) if cli.command.as_ref().is_some_and(is_ours) == stays => {}
            Ok(_) => wrong.push(format!("{line}: stays when unread: {stays}")),
            Err(why) => wrong.push(format!("{line}: {why}")),
        }
        seen.insert(verb);
    }
    let all = crate::Cli::spec().root.subcommands;
    let names = all.iter().map(|command| command.cmd.name);
    let missing = names.filter(|name| !seen.contains(*name));
    wrong.extend(missing.map(|name| format!("no line for {name}")));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn nothing_is_handed_to_this_phux_or_to_what_is_none() {
    let own = i32::try_from(std::process::id()).unwrap();
    assert!(Kept::of(own).is_err());
    let mut other = Process::new("sleep").arg("60").spawn().unwrap();
    let pid = i32::try_from(other.id()).unwrap();
    let of_other = Kept::of(pid);
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(of_other.is_err());
}

#[test]
fn a_file_of_another_kind_is_not_trusted() {
    assert!(!is_trusted(&std::fs::metadata("/").unwrap()));
    let this = std::env::current_exe().unwrap();
    assert!(!is_trusted(&std::fs::metadata(this).unwrap()));
}

/// A server whose version an update has removed: the newest one that gets
/// there answers for it, and no other.
#[test]
fn the_newest_that_reaches_it_stands_in() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let keep = |version: &str, script: &str, age: u64| -> io::Result<PathBuf> {
        let program = root.join("Versions").join(version).join(PROGRAM);
        program.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
        let made = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        let file = std::fs::File::options().append(true).open(&program)?;
        file.set_modified(made)?;
        Ok(program)
    };
    let socket = Path::new("/run/phux.sock");
    let within = |time| {
        let until = Instant::now() + time;
        newest_of(&root, |program| lists(program, socket, until))
    };
    let found = || within(SEARCHES_WITHIN);
    assert_eq!(found(), Ok(None));
    let answers = "[ \"$1 $PHUX_SOCKET\" = \"ls /run/phux.sock\" ] && [ -n \"$_PHUX_HANDED_BY\" ]";
    keep("v0.1.0", answers, 30)?;
    let newer = keep("v0.2.0", answers, 20)?;
    keep("blood.2", "exit 1", 10)?;
    std::fs::create_dir_all(root.join("Versions/empty"))?;
    std::os::unix::fs::symlink("blood.2", root.join("Versions/Current"))?;
    assert_eq!(found(), Ok(Some(newer)));
    // The time is for all of them together, and nobody knows what the others say.
    keep("v0.3.0", "exec tail -f /dev/null", 5)?;
    assert_eq!(within(Duration::from_millis(200)), Err(TimeUp::Timeout));
    Ok(())
}

/// Our own tests take that version as the last 1.x too.
#[test]
fn the_way_back_is_to_the_last_1x() -> Result<(), Box<dyn std::error::Error>> {
    let old: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../.config/old-phux.json"))?;
    let version = old["version"].as_str().ok_or("no version")?;
    assert!(back_to_one!().ends_with(&format!("--version v{version}")));
    Ok(())
}
