//! `docs/creators.md`, played line by line. An author writes a creator from
//! that page alone, so every message in it must be exactly what is said.

use std::collections::BTreeMap;

use phux_creator_kit::{Host, Link, PATIENCE, Use, link, owner};
use phux_resource::creator::{AnswerVerdict, OpaqueText};
use serde_json::{Value, json};

use super::puppet::{key, none};
use super::support::run;

/// One thing the page shows.
#[derive(Debug)]
enum Step {
    You(Value),
    Phux(Value),
    Drops,
}

/// The conversation in the page: each JSON block belongs to whoever the last
/// bold line names, and may hold several messages.
fn conversation() -> Vec<Step> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let page = std::path::Path::new(&root).join("../../docs/creators.md");
    let page = std::fs::read_to_string(page).unwrap();
    let mut steps = Vec::new();
    let mut you = false;
    let mut json: Option<String> = None;
    for line in page.lines() {
        if let Some(text) = &mut json {
            if line != "```" {
                text.push_str(line);
                text.push('\n');
                continue;
            }
            let read = serde_json::Deserializer::from_str(text).into_iter::<Value>();
            let messages = read.map(|message| message.unwrap_or_else(|e| panic!("{e}: {text}")));
            steps.extend(messages.map(if you { Step::You } else { Step::Phux }));
            json = None;
        }
        match line {
            "**You send**" => you = true,
            "**phux sends**" => you = false,
            "```json" => json = Some(String::new()),
            line if line.starts_with("**The connection drops.**") => steps.push(Step::Drops),
            _ => {}
        }
    }
    steps
}

/// What the page writes for a key or a secret, and what it is here. The page
/// must use one name for one thing, but which is up to it.
#[derive(Debug, Default)]
struct Names(BTreeMap<String, String>);

impl Names {
    fn is_name(text: &str) -> bool {
        let key = text.len() == 26 && text.bytes().all(|b| b.is_ascii_alphanumeric());
        key || (text.len() == 44 && text.ends_with('='))
    }

    /// Check that `said` is what the page has, and learn its names.
    fn learn(&mut self, page: &Value, said: &Value, at: &str) {
        match (page, said) {
            (Value::String(page), Value::String(said)) if Self::is_name(page) => {
                let known = self.0.entry(page.clone()).or_insert_with(|| said.clone());
                assert_eq!(known, said, "{at}: the page's {page} is two things");
            }
            (Value::Object(page), Value::Object(said)) => {
                let names = |map: &serde_json::Map<String, Value>| {
                    map.keys()
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>()
                };
                assert_eq!(names(page), names(said), "{at}: other fields");
                for (name, value) in page {
                    self.learn(value, &said[name], &format!("{at}.{name}"));
                }
            }
            (Value::Array(page), Value::Array(said)) => {
                assert_eq!(page.len(), said.len(), "{at}");
                for (n, (page, said)) in page.iter().zip(said).enumerate() {
                    self.learn(page, said, &format!("{at}.{n}"));
                }
            }
            (page, said) => assert_eq!(page, said, "{at}"),
        }
    }

    fn fill_in(&self, page: &Value) -> Value {
        match page {
            Value::String(text) => json!(self.0.get(text).unwrap_or(text)),
            Value::Array(members) => members.iter().map(|m| self.fill_in(m)).collect(),
            Value::Object(fields) => {
                let fields = fields.iter();
                let fields = fields.map(|(name, value)| (name.clone(), self.fill_in(value)));
                Value::Object(fields.collect())
            }
            other => other.clone(),
        }
    }
}

/// What someone in phux does so that phux says `message`.
fn cause(host: &Host, message: &Value) {
    let host = host.clone();
    match message["type"].as_str().unwrap() {
        "block_call" => {
            let block = key(&message["of"]);
            let call = &message["call"];
            let args = serde_json::from_value::<OpaqueText>(call["args"].clone()).unwrap();
            let used = Use {
                method: call["method"].as_str().unwrap().parse().unwrap(),
                args: args.0,
                from: owner(),
            };
            tokio::task::spawn_local(async move {
                let operation = host.operation();
                host.call(block, used, operation).await.unwrap();
            });
        }
        "block_answer" => {
            let block = key(message);
            let reply = serde_json::from_value(message["answer"]["reply"].clone()).unwrap();
            let ask = host.asks(block).remove(0);
            let answer = host.reply_to(&ask, reply, owner());
            tokio::task::spawn_local(async move {
                let verdict = host.answer(block, answer).await;
                assert_eq!(verdict, AnswerVerdict::Taken);
            });
        }
        "block_closed" => host.close(key(message)).unwrap(),
        _ => {}
    }
}

fn connect(host: &Host) -> Link {
    let (ours, theirs) = link();
    drop(host.connect(&"acme.rooms".parse().unwrap(), theirs));
    ours
}

async fn next(end: &mut Link, wanted: &str) -> Value {
    let line = tokio::time::timeout(PATIENCE, end.recv.recv()).await;
    let line = line.unwrap_or_else(|_| panic!("phux never says {wanted}"));
    serde_json::from_str(&line.expect("still connected")).unwrap()
}

#[test]
fn the_guides_conversation_is_exact() {
    run(async {
        let steps = conversation();
        assert!(steps.len() > 15, "only {} steps", steps.len());
        let host = Host::new();
        let mut end = connect(&host);
        let mut names = Names::default();
        let mut room = None;
        for step in &steps {
            host.settle().await;
            match step {
                Step::You(message) => {
                    let line = names.fill_in(message).to_string();
                    end.send.send(line).await.unwrap();
                }
                Step::Phux(page) => {
                    let filled = names.fill_in(page);
                    if page["type"] == "block_closed" {
                        // Not on the page: something with the name in it that
                        // only going private takes away.
                        let keep = json!({
                            "type": "block_keep", "block": filled["block"],
                            "run": filled["run"], "generation": filled["generation"],
                            "saved": {"format": "x/1", "bytes": "UmVsZWFzZSBwbGFu"},
                        });
                        end.send.send(keep.to_string()).await.unwrap();
                        host.settle().await;
                        room = Some(key(&filled));
                    }
                    cause(&host, &filled);
                    let what = page["type"].as_str().unwrap();
                    let said = next(&mut end, what).await;
                    names.learn(page, &said, what);
                }
                Step::Drops => end = connect(&host),
            }
        }
        host.settle().await;
        assert_eq!(host.faults(), none());
        assert_eq!(host.notes(), none(), "the page sends a field nobody knows");
        assert!(
            end.recv.try_recv().is_err(),
            "phux says more than the page has"
        );
        // And it left what the page says it leaves: the id, and nothing else.
        let model = host.model();
        let acme = "acme.rooms".parse().unwrap();
        assert!(model.external(&acme, &"r-81".parse().unwrap()).is_some());
        assert_eq!(host.blocks_of(&acme), []);
        assert_eq!(host.owed_stops(), []);
        assert_eq!(host.kept(room.expect("the page closes it")), None);
        let stored = format!("{:?}", host.stored().unwrap());
        assert!(!stored.contains("Release plan"), "{stored}");
    });
}

/// What the page says in words is what the contract says in numbers.
#[test]
fn the_guides_numbers_are_the_contracts() {
    use phux_resource::creator::{REMEMBER_MS, TELL};
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let page = std::path::Path::new(&root).join("../../docs/creators.md");
    let page = std::fs::read_to_string(page).unwrap();
    assert_eq!(REMEMBER_MS, 24 * 60 * 60 * 1000);
    assert!(page.contains("Remember finished operations for 24 hours."));
    assert!(page.contains(TELL));
    let checks = phux_creator_kit::conformance::check(
        phux_creator_kit::conformance::Clock::Paused,
        phux_creator_kit::TimerSubject::default,
    );
    let count = format!("runs {} checks", checks.0.len());
    assert!(page.contains(&count), "it {count}");
}
