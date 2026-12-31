use std::error::Error;
use std::path::Path;

use phux_protocol::v2::talk::Cut;
use phux_resource::proc_query::has_ended;
use tokio::time::timeout;

use super::*;
use crate::talk::{Heard, Talk, pair};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const PATIENCE: Duration = Duration::from_secs(20);

/// A shell that plays the program, and what says that it may run.
fn played(script: &str) -> (Program, watch::Sender<()>) {
    let (may, allowed) = watch::channel(());
    let script = script.to_owned();
    let starts = move || {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(&script);
        Ok(command)
    };
    let reader = Reader {
        provider: "claude".to_owned(),
        env: Vec::new(),
        starts: Arc::new(starts),
        allowed,
    };
    let program = Program {
        reader,
        agent: (1, None),
        cwd: "/here".into(),
        env: vec![("WHERE".to_owned(), "/there".to_owned())],
    };
    (program, may)
}

fn begin(program: Program) -> (Talk, Heard) {
    let (ours, heard, far) = pair();
    tokio::task::spawn(talk(program, "ses 1".to_owned(), far));
    (ours, heard)
}

async fn next(heard: &mut Heard) -> Tested<News> {
    let news = timeout(PATIENCE, heard.next()).await?;
    Ok(news.ok_or("the talk is over")?)
}

/// Why it is over, once it is.
async fn ends(heard: &mut Heard) -> Tested<String> {
    let mut cut = Cut::default();
    while let Some(news) = timeout(PATIENCE, heard.next()).await? {
        match news {
            News::Cut(now) => cut = now,
            News::Changes(changes) => changes.into_iter().for_each(|change| cut.take(change)),
            News::Questions(_) => return Err("it asks nothing".into()),
        }
    }
    assert_eq!(cut.state.phase, Phase::Refused);
    Ok(cut.state.why.ok_or("it does not say why")?)
}

/// Answers as an agent does that has said `$1` before.
const LOADS: &str = r#"
read -r begins; echo '{"id":0,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}'
says() { echo '{"method":"session/update","params":{"sessionId":"ses 1","update":'"$1"'}}'; }
said() { says '{"sessionUpdate":"user_message_chunk","messageId":"'$1'","content":{"type":"text","text":"'"$2"'"}}'; }
read -r loads
said a Hi
echo '{"id":1,"result":{}}'
"#;

/// All there is once `until` holds.
async fn known(heard: &mut Heard, until: impl Fn(&Cut) -> bool) -> Tested<Cut> {
    let mut cut = Cut::default();
    while !until(&cut) {
        match next(heard).await? {
            News::Cut(now) => cut = now,
            News::Changes(changes) => {
                for change in changes {
                    cut.take(change);
                }
            }
            News::Questions(_) => return Err("it asks nothing".into()),
        }
    }
    Ok(cut)
}

#[tokio::test]
async fn it_says_what_there_is_and_what_comes() -> Tested {
    let script = format!(
        r#"{LOADS}
case "$loads $WHERE" in *'"sessionId":"ses 1"'*' /there') ;; *) exit 1;; esac
case $loads in *'"cwd":"/here"'*) ;; *) exit 1;; esac
said a ' You'
echo '{{"id":"x","method":"session/request_permission","params":{{}}}}'
read -r no
case $no in *'"cancelled"'*) said b no;; esac
exec sleep 600"#
    );
    let (program, _may) = played(&script);
    let (_talk, mut heard) = begin(program);
    let cut = known(&mut heard, |cut| cut.entries.len() == 2).await?;
    let texts: Vec<_> = cut
        .entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(
        (texts, cut.state.phase),
        (vec!["Hi You", "no"], Phase::Live)
    );
    Ok(())
}

#[tokio::test]
async fn it_is_over_when_it_ends_or_makes_no_sense() -> Tested {
    let long = format!(
        "head -c {} /dev/zero | tr '\\0' x; sleep 600",
        MAX_LINE_BYTES + 2
    );
    let later = format!("{LOADS} sleep 0.2; echo secret; exec sleep 600");
    let no = r#"echo '{"id":0,"error":{"code":1,"message":"No such session"}}'; exec sleep 600"#;
    for (script, why) in [
        ("exit 1", ENDED),
        (
            "echo secret; exec sleep 600",
            "phux does not understand the program that reads this conversation",
        ),
        (long.as_str(), TOO_LONG),
        (
            later.as_str(),
            "phux does not understand the program that reads this conversation",
        ),
        (no, "No such session"),
    ] {
        let (program, _may) = played(script);
        let (_talk, mut heard) = begin(program);
        assert_eq!(ends(&mut heard).await?, why, "{script}");
    }
    let (mut program, _may) = played("");
    program.reader.starts = Arc::new(|| Ok(Command::new("/nobody/has/this")));
    let (_talk, mut heard) = begin(program);
    assert_eq!(ends(&mut heard).await?, CANT_START);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn one_that_never_answers_is_over() -> Tested {
    let (program, _may) = played("exec sleep 600");
    let (_talk, mut heard) = begin(program);
    // The clock goes on by itself, as nothing else happens.
    let why = async {
        let Some(News::Cut(cut)) = heard.next().await else {
            return None;
        };
        cut.state.why
    };
    assert_eq!(why.await.as_deref(), Some(TOO_SLOW));
    Ok(())
}

/// The numbers of the program and of one that it started.
async fn started(at: &Path) -> Tested<Vec<i32>> {
    let read = async {
        loop {
            let text = std::fs::read_to_string(at).unwrap_or_default();
            let all: Vec<i32> = text.lines().filter_map(|pid| pid.parse().ok()).collect();
            if all.len() == 2 {
                return all;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    Ok(timeout(PATIENCE, read).await?)
}

async fn are_gone(all: &[i32]) -> Tested {
    let gone = async {
        // One that nobody waited for yet has ended all the same.
        let is_gone = |pid: &i32| has_ended(*pid) || process_start_time(*pid).is_none();
        while !all.iter().all(is_gone) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    Ok(timeout(PATIENCE, gone).await?)
}

#[tokio::test]
async fn it_ends_with_all_it_started_when_nobody_wants_it_or_may_have_it() -> Tested {
    for is_forbidden in [false, true] {
        let dir = tempfile::tempdir()?;
        let at = dir.path().join("pids");
        let script = format!(
            "{LOADS} trap '' TERM; sleep 600 & echo $$ > '{0}'; echo $! >> '{0}'; wait",
            at.display()
        );
        let (program, may) = played(&script);
        let (talk, mut heard) = begin(program);
        let all = started(&at).await?;
        if is_forbidden {
            drop(may);
            assert_eq!(ends(&mut heard).await?, NOT_ALLOWED);
        } else {
            drop(talk);
        }
        are_gone(&all).await?;
    }
    Ok(())
}

#[tokio::test]
async fn it_is_told_nothing() -> Tested {
    let (program, _may) = played(&format!("{LOADS} exec sleep 600"));
    let (talk, _heard) = begin(program);
    let stopped = timeout(PATIENCE, talk.stop()).await?;
    assert!(
        matches!(stopped, Err(CallFailed::Refused { .. })),
        "{stopped:?}"
    );
    Ok(())
}

/// Whoever reads slowly gets the newest, and nothing piles up meanwhile.
#[tokio::test]
async fn one_that_says_much_is_kept_within_limits() -> Tested {
    let script = format!(
        r"{LOADS}
i=0; while [ $i -lt 3000 ]; do i=$((i+1)); said $i x; done
exec sleep 600"
    );
    let (program, _may) = played(&script);
    let (_talk, mut heard) = begin(program);
    let is_last = |cut: &Cut| cut.entries.last().is_some_and(|last| last.id == "u3000");
    let cut = known(&mut heard, is_last).await?;
    assert!(
        cut.older && cut.entries.len() == 200,
        "{}",
        cut.entries.len()
    );
    Ok(())
}

/// One that says after each load that all is another one, which has everyone
/// sent all of it.
#[tokio::test]
async fn one_that_always_changes_is_loaded_once_a_second() -> Tested {
    let script = format!(
        r#"{LOADS}
changed() {{ echo '{{"method":"_phux/session/changed"}}'; }}
changed; changed
while read -r loads; do
    said a Hi
    echo '{{"id":1,"result":{{}}}}'
    changed; changed; changed
done"#
    );
    let (program, _may) = played(&script);
    let (_talk, mut heard) = begin(program);
    next(&mut heard).await?;
    let ends = Instant::now() + LOADS_EVERY * 5 / 2;
    let mut cuts = 0;
    while let Ok(Some(news)) = tokio::time::timeout_at(ends, heard.next()).await {
        assert!(matches!(news, News::Cut(_)), "{news:?}");
        cuts += 1;
    }
    assert_eq!(cuts, 2);
    Ok(())
}

/// Only a process that is in front counts, and only one that somebody named.
#[test]
fn the_agent_has_to_be_in_front() -> Tested {
    let (program, _may) = played("");
    let of = |leader, pid| Program::of(program.reader.clone(), leader, pid);
    let me = i32::try_from(std::process::id())?;
    let group = nix::unistd::getpgrp().as_raw();
    assert_eq!(of(group, None).err(), Some(NoService::NoApi));
    assert_eq!(of(group, Some(1)).err(), Some(NoService::NotInFront));
    let mine = of(group, Some(me)).map_err(|why| why.to_string())?;
    assert_eq!(mine.agent.0, me);
    assert_eq!(mine, of(group, Some(me)).map_err(|why| why.to_string())?);
    Ok(())
}
