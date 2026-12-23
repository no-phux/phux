//! A program of our own that says whatever a test tells it to.

use phux_core::block::{BlockKey, CreatorName, RunState};
use phux_creator_kit::{Core, Form, Link, PATIENCE, link};
use serde_json::{Value, json};

use crate::core::Server;

pub struct Puppet {
    pub end: Link,
    pub id: phux_server::creators::ConnId,
    pub generation: Value,
    /// What it was told when it registered.
    pub ready: Value,
}

/// Let everything already on its way arrive.
pub async fn settle() {
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
}

impl Puppet {
    /// Registered, with an empty list.
    pub async fn new(server: &Server, name: &str) -> Self {
        Self::with(server, name, Value::Null).await
    }

    /// Back as the one that follows from it. Its old connection is left for
    /// the server to replace.
    pub async fn again(&self, server: &Server, name: &str) -> Self {
        Self::with(server, name, self.ready["proof"].clone()).await
    }

    pub async fn with(server: &Server, name: &str, proof: Value) -> Self {
        let mut puppet = Self::silent(server, name);
        puppet.register(name, proof).await;
        puppet.ready().await;
        puppet.list_done().await;
        puppet
    }

    /// Only connected.
    pub fn silent(server: &Server, name: &str) -> Self {
        let (end, theirs) = link();
        let name: CreatorName = name.parse().unwrap();
        let (_, id) = server.attach(&name, Form::Outside, theirs);
        Self {
            end,
            id,
            generation: Value::Null,
            ready: Value::Null,
        }
    }

    pub async fn register(&self, name: &str, proof: Value) {
        self.register_as(&declaration(name), proof).await;
    }

    pub async fn register_as(&self, declaration: &Value, proof: Value) {
        let register = json!({
            "type": "creator_register", "declaration": declaration, "proof": proof,
        });
        self.say(&register).await;
    }

    pub async fn ready(&mut self) {
        self.ready = self.hear("creator_ready").await;
        self.generation = self.ready["generation"].clone();
    }

    pub async fn list_done(&self) {
        self.say(&json!({"type": "list_done"})).await;
        settle().await;
    }

    /// Say something, under its own registration unless it names another.
    pub async fn say(&self, message: &Value) {
        let mut message = message.clone();
        if message["generation"].is_null() && message["type"] != "creator_register" {
            message["generation"] = self.generation.clone();
        }
        self.end.send.send(message.to_string()).await.unwrap();
    }

    /// The next message of one type. Any other that comes first is gone.
    pub async fn hear(&mut self, what: &str) -> Value {
        let mut passed = Vec::new();
        let next = async {
            loop {
                let line = self.end.recv.recv().await;
                let line = line.unwrap_or_else(|| panic!("cut before {what}, after {passed:?}"));
                let line: Value = serde_json::from_str(&line).unwrap();
                if line["type"] == what {
                    return line;
                }
                passed.push(line.to_string());
            }
        };
        let heard = tokio::time::timeout(PATIENCE, next).await;
        heard.unwrap_or_else(|_| panic!("never heard {what}"))
    }

    /// Everything that has arrived, by type.
    pub async fn heard(&mut self) -> Vec<Value> {
        settle().await;
        let mut all = Vec::new();
        while let Ok(line) = self.end.recv.try_recv() {
            all.push(serde_json::from_str(&line).unwrap());
        }
        all
    }

    /// Whether the server has let it go.
    pub async fn is_cut(&self) -> bool {
        settle().await;
        self.end.recv.is_closed()
    }

    /// Announce `external` and say where it is now.
    pub async fn announce(&mut self, external: &str, more: &Value) -> Value {
        let answer = self.announced(external, more).await;
        let known = answer["ok"]
            .get("new")
            .or_else(|| answer["ok"].get("known"))
            .unwrap_or_else(|| panic!("{answer}"));
        json!({"block": known["block"]["block"], "run": known["run"]})
    }

    pub async fn announced(&mut self, external: &str, more: &Value) -> Value {
        let mut announce = json!({"external": external, "flavor": "thing"});
        let more = more.as_object().unwrap().clone();
        announce.as_object_mut().unwrap().extend(more);
        self.say(&json!({"type": "block_announce", "announce": announce}))
            .await;
        self.hear("block_announced").await["answer"].clone()
    }

    /// Say something about a run.
    pub async fn about(&self, at: &Value, what: &str, more: &Value) {
        let mut message = json!({"type": what, "block": at["block"], "run": at["run"]});
        let more = more.as_object().unwrap().clone();
        message.as_object_mut().unwrap().extend(more);
        self.say(&message).await;
    }
}

pub fn declaration(name: &str) -> Value {
    let observe = json!({"verbs": ["observe"]});
    let facts = json!({
        "placeable": true, "needs_binding": false, "can_be_bound_to": true,
        "can_run_again": false, "controllable": false, "ends_with": "itself",
        "holds_server": false, "converses": true,
    });
    json!({
        "name": name, "version": "1", "contract": 1,
        "flavors": [
            {
                "name": "thing", "title": "Thing", "options_format": "x/1",
                "outputs": [{
                    "name": "log", "delivery": "log", "formats": ["x/1"], "watch": observe,
                }],
                "events": [{"name": "boo", "need": observe}],
                "methods": [{
                    "name": "peek", "effect": "read", "need": observe, "timeout_ms": 1000,
                }],
                "facts": facts,
            },
            {
                "name": "job", "title": "Job", "opens": true, "options_format": "x/1",
                "facts": facts,
            },
        ],
    })
}

pub fn key(at: &Value) -> BlockKey {
    at["block"].as_str().unwrap().parse().unwrap()
}

pub fn state(server: &Server, block: BlockKey) -> Option<RunState> {
    let model = Core::model(server);
    Some(model.block(block)?.run.as_ref()?.state)
}

pub fn generation(server: &Server, block: BlockKey) -> Value {
    let model = Core::model(server);
    json!(model.block(block).unwrap().run.as_ref().unwrap().generation)
}

pub fn types(messages: &[Value]) -> Vec<&str> {
    let types = messages.iter().map(|message| message["type"].as_str());
    types.map(Option::unwrap).collect()
}
