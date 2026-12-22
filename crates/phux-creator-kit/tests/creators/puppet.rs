//! A creator that says whatever a test tells it to.

use phux_core::block::BlockKey;
use phux_creator_kit::{Host, Link, PATIENCE, link};
use serde_json::{Value, json};

pub(crate) const fn none() -> Vec<String> {
    Vec::new()
}

/// A program of our own under the name `name`, spoken for by the test.
pub(crate) struct Puppet {
    pub(crate) end: Link,
    pub(crate) generation: Value,
    /// What it was told when it registered.
    pub(crate) ready: Value,
}

impl Puppet {
    pub(crate) async fn new(host: &Host, name: &str) -> Self {
        let mut declaration = declaration();
        declaration["name"] = json!(name);
        Self::with(host, &declaration, Value::Null).await
    }

    pub(crate) async fn with(host: &Host, declaration: &Value, proof: Value) -> Self {
        let (end, theirs) = link();
        let name = declaration["name"].as_str().unwrap().parse().unwrap();
        drop(host.connect(&name, theirs));
        let mut puppet = Self {
            end,
            generation: Value::Null,
            ready: Value::Null,
        };
        let register = json!({
            "type": "creator_register", "declaration": declaration, "proof": proof,
        });
        puppet.say(&register).await;
        puppet.ready = puppet.hear("creator_ready").await;
        puppet.generation = puppet.ready["generation"].clone();
        puppet.say(&json!({"type": "list_done"})).await;
        host.settle().await;
        puppet
    }

    /// Come back as the one that follows from it. Its old connection is left
    /// for core to replace.
    pub(crate) async fn again(&self, host: &Host) -> Self {
        Self::with(host, &declaration(), self.ready["proof"].clone()).await
    }

    /// Say something, under its own registration unless it names another.
    pub(crate) async fn say(&self, message: &Value) {
        let mut message = message.clone();
        if message["generation"].is_null() && message["type"] != "creator_register" {
            message["generation"] = self.generation.clone();
        }
        self.end.send.send(message.to_string()).await.unwrap();
    }

    /// The next message of one type. Any other that comes first is gone, so
    /// ask for them in the order they are sent.
    pub(crate) async fn hear(&mut self, what: &str) -> Value {
        let mut passed = Vec::new();
        let next = async {
            loop {
                let line = self.end.recv.recv().await.expect("still connected");
                let line: Value = serde_json::from_str(&line).unwrap();
                if line["type"] == what {
                    return line;
                }
                passed.push(line["type"].to_string());
            }
        };
        let heard = tokio::time::timeout(PATIENCE, next).await;
        heard.unwrap_or_else(|_| panic!("never heard {what}, only {passed:?}"))
    }

    /// Announce `external` and say where it is now.
    pub(crate) async fn announce(&mut self, external: &str, more: &Value) -> Value {
        let mut announce = json!({"external": external, "flavor": "thing"});
        announce
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.say(&json!({"type": "block_announce", "announce": announce}))
            .await;
        let answer = self.hear("block_announced").await["answer"].clone();
        let known = if answer["ok"]["new"].is_null() {
            &answer["ok"]["known"]
        } else {
            &answer["ok"]["new"]
        };
        json!({"block": known["block"]["block"], "run": known["run"]})
    }

    pub(crate) async fn about(&self, at: &Value, what: &str, more: &Value) {
        let mut message = json!({"type": what, "block": at["block"], "run": at["run"]});
        message
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.say(&message).await;
    }
}

pub(crate) fn declaration() -> Value {
    let observe = json!({"verbs": ["observe"]});
    json!({
        "name": "evil.app", "version": "1", "contract": 1,
        "flavors": [{
            "name": "thing", "title": "Thing", "options_format": "x/1",
            "outputs": [{
                "name": "log", "delivery": "log", "formats": ["x/1"], "watch": observe,
            }],
            "events": [{"name": "boo", "need": observe}],
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": true,
                "can_run_again": false, "controllable": false, "ends_with": "itself",
                "holds_server": false, "converses": true,
            },
        }],
    })
}

pub(crate) fn key(at: &Value) -> BlockKey {
    at["block"].as_str().unwrap().parse().unwrap()
}
