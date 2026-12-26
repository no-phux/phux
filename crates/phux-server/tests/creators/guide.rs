//! `docs/creators.md`, played line by line against the registry. An author
//! writes a creator from that page alone.

use std::collections::BTreeMap;

use phux_core::block::{CreatorName, Evidence, ExternalId};
use phux_creator_kit::{Core, Use, owner};
use phux_resource::creator::{Answer, AnswerVerdict, OpaqueText};
use serde_json::Value;

use crate::core::{Server, run};
use crate::puppet::{Puppet, key, settle};

#[derive(Debug)]
enum Step {
    You(Value),
    Phux(Value),
    Drops,
}

/// Each JSON block belongs to whoever the last bold line names.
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

/// What the page writes for a key, a secret or a request, and what it is
/// here.
#[derive(Debug, Default)]
struct Names(BTreeMap<String, Value>);

impl Names {
    fn is_name(field: &str, value: &Value) -> bool {
        value.as_str().map_or(field == "request", |text| {
            let is_key = text.len() == 26 && text.bytes().all(|b| b.is_ascii_alphanumeric());
            is_key || (text.len() == 44 && text.ends_with('='))
        })
    }

    /// Check that `said` is what the page has, and learn its names.
    fn learn(&mut self, field: &str, page: &Value, said: &Value) {
        match (page, said) {
            (page, said) if Self::is_name(field, page) => {
                let known = self
                    .0
                    .entry(page.to_string())
                    .or_insert_with(|| said.clone());
                assert_eq!(known, said, "{field}: the page's {page} is two things");
            }
            (Value::Object(page), Value::Object(said)) => {
                let (a, b): (Vec<_>, Vec<_>) = (page.keys().collect(), said.keys().collect());
                assert_eq!(a, b, "{field}: other fields");
                for (name, value) in page {
                    self.learn(name, value, &said[name]);
                }
            }
            (Value::Array(page), Value::Array(said)) => {
                assert_eq!(page.len(), said.len(), "{field}");
                for (page, said) in page.iter().zip(said) {
                    self.learn(field, page, said);
                }
            }
            (page, said) => assert_eq!(page, said, "{field}"),
        }
    }

    fn fill_in(&self, field: &str, page: &Value) -> Value {
        match page {
            page if Self::is_name(field, page) => {
                self.0.get(&page.to_string()).unwrap_or(page).clone()
            }
            Value::Array(members) => members.iter().map(|m| self.fill_in(field, m)).collect(),
            Value::Object(fields) => {
                let fields = fields.iter();
                fields
                    .map(|(name, value)| (name.clone(), self.fill_in(name, value)))
                    .collect()
            }
            other => other.clone(),
        }
    }
}

/// What someone in phux does so that phux says `message`.
fn cause(server: &Server, message: &Value) {
    let server = server.clone();
    let operation = phux_core::OperationId::from_bytes([0x0c; 16]);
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
            let name: CreatorName = "acme.rooms".parse().unwrap();
            let result = Core::ask(&server, &name, Some(block), used, Some(operation));
            tokio::task::spawn_local(async move { result.await.unwrap() });
        }
        "block_answer" => {
            let block = key(message);
            let ask = server.see(|registry| registry.asks(block).remove(0));
            let answer = Answer {
                ask: ask.id,
                revision: ask.revision,
                operation: phux_core::OperationId::from_bytes([0x0d; 16]),
                by: owner(),
                reply: serde_json::from_value(message["answer"]["reply"].clone()).unwrap(),
            };
            // The guide's question is for a person.
            let mut unplaced = answer.clone();
            unplaced.by.evidence = Evidence::Unconfirmed.into();
            let refused = Core::answer(&server, block, unplaced);
            let verdict = Core::answer(&server, block, answer);
            tokio::task::spawn_local(async move {
                assert!(
                    matches!(refused.await, AnswerVerdict::Refused { why } if why.contains("can't tell"))
                );
                assert_eq!(verdict.await, AnswerVerdict::Taken);
            });
        }
        "block_closed" => Core::close(&server, key(message)).unwrap(),
        _ => {}
    }
}

#[test]
fn the_guides_conversation_is_exact() {
    run(async {
        let steps = conversation();
        assert!(steps.len() > 15, "only {} steps", steps.len());
        let server = Server::new();
        let mut room = Puppet::silent(&server, "acme.rooms");
        let mut names = Names::default();
        for step in &steps {
            settle().await;
            match step {
                Step::You(message) => {
                    let line = names.fill_in("", message).to_string();
                    room.end.send.send(line).await.unwrap();
                }
                Step::Phux(page) => {
                    cause(&server, &names.fill_in("", page));
                    settle().await;
                    let said = room.end.recv.try_recv();
                    let said = said.unwrap_or_else(|_| panic!("phux never says {page}"));
                    names.learn("", page, &serde_json::from_str(&said).unwrap());
                }
                Step::Drops => room = Puppet::silent(&server, "acme.rooms"),
            }
        }
        // Nothing was refused, and nothing said that the page does not have.
        assert_eq!(room.heard().await, Vec::<Value>::new());
        // And it left what the page says it leaves: the id, and nothing else.
        let model = Core::model(&server);
        let acme: CreatorName = "acme.rooms".parse().unwrap();
        let id: ExternalId = "r-81".parse().unwrap();
        assert!(model.external(&acme, &id).is_some());
        assert_eq!(model.blocks().count(), 0);
        assert_eq!(model.stops().count(), 0);
        let written = server.written();
        assert!(!written.contains("Release plan"));
        assert!(written.contains("r-81"), "it looks in the right place");
    });
}
