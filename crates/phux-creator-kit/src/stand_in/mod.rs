//! Creators phux does not own.
//!
//! These are what their authors would write from the message list alone: they
//! use no phux type, and a test keeps it that way. If the messages change
//! shape, they break, and so would every program like them. Each is plain
//! state: a line in, lines out. Whoever carries the lines may drop them at
//! any moment, and they are never told.
//!
//! [`StandIn`] is `acme.campfire`, a small chat service that was running
//! before phux and goes on without it. Several people use it. Alice is in
//! both conversations and has linked her account to the phux owner; Bob is in
//! one. Whoever asks through phux is checked here, on every request: phux
//! letting someone in says nothing about who may read Alice's taxes.
//!
//! [`Timer`] is `acme.timer`, which runs things when phux asks.

mod declaration;
mod mouth;
mod talk;
mod timer;

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use declaration::declaration;
use mouth::Mouth;
use talk::{Talk, about, person, question, text};
pub use timer::{NAME as TIMER, Timer};

/// The name it is installed under.
pub const NAME: &str = "acme.campfire";

const TELL: &str = "phux.tell/1";

/// The chat service, and its end of a connection to phux.
#[derive(Debug, Clone)]
pub struct StandIn {
    talks: Vec<Talk>,
    /// What phux knows it by when it comes back.
    proof: Value,
    /// Its registration on this connection.
    generation: Value,
    mouth: Mouth,
    /// Another copy of it took its place. It stays away until a person starts
    /// it again.
    replaced: bool,
    /// What each named request got, so a repeat gets the same. A service that
    /// runs for years forgets each after 24 hours.
    done: BTreeMap<String, Value>,
}

impl Default for StandIn {
    fn default() -> Self {
        let talk = |id: &str, name: &str, members: &[&str]| Talk {
            id: id.to_owned(),
            name: name.to_owned(),
            members: members.iter().map(|name| (*name).to_owned()).collect(),
            said: Vec::new(),
            question: None,
            closed: false,
            private: false,
            at: None,
        };
        let mut service = Self {
            talks: vec![
                talk("c-1", "Release plan", &["alice", "bob"]),
                talk("c-2", "Alice's taxes", &["alice"]),
            ],
            proof: Value::Null,
            generation: Value::Null,
            mouth: Mouth::default(),
            replaced: false,
            done: BTreeMap::new(),
        };
        service.talks[0].say("bob", "Shall we ship on Friday?");
        service.talks[0].say("alice", "If the tests pass.");
        service
    }
}

impl StandIn {
    /// Go on from what [`Self::saved`] wrote. Anything else starts it anew.
    #[must_use]
    pub fn load(saved: &str) -> Self {
        let json: Value = serde_json::from_str(saved).unwrap_or_default();
        let Some(talks) = json["talks"].as_array() else {
            return Self::default();
        };
        let done = json["done"].as_object().cloned().unwrap_or_default();
        Self {
            talks: talks.iter().map(Talk::load).collect(),
            proof: json["proof"].clone(),
            generation: Value::Null,
            mouth: Mouth::default(),
            replaced: false,
            done: done.into_iter().collect(),
        }
    }

    /// Everything it must not forget. Written before it says anything, so it
    /// never promised what it does not remember.
    #[must_use]
    pub fn saved(&self) -> String {
        let talks: Vec<_> = self.talks.iter().map(Talk::save).collect();
        json!({"talks": talks, "proof": self.proof, "done": self.done}).to_string()
    }

    /// A new connection to phux. The old one is gone, and whatever was on
    /// its way with it.
    pub fn connect(&mut self) -> Vec<String> {
        self.mouth = Mouth::default();
        for talk in &mut self.talks {
            talk.at = None;
        }
        let register = json!({
            "type": "creator_register",
            "declaration": declaration(),
            "proof": self.proof,
        });
        vec![register.to_string()]
    }

    /// Whether it would connect again if the connection broke.
    #[must_use]
    pub const fn redials(&self) -> bool {
        !self.replaced
    }

    /// Alice writes in every conversation, from her own phone.
    pub fn stir(&mut self) -> Vec<String> {
        for n in 0..self.talks.len() {
            let from = self.talks[n].said.len();
            self.talks[n].say("alice", "Good morning.");
            self.show_from(n, from);
        }
        self.mouth.flush()
    }

    /// Someone makes the first shared conversation private, at Acme. Says its
    /// id and its name, and what phux hears of it now.
    pub fn go_private(&mut self) -> Option<(String, String, Vec<String>)> {
        let talk = self.talks.iter_mut().find(|talk| !talk.private)?;
        talk.private = true;
        if let Some(at) = talk.at.take() {
            let why = json!({"why": "not_shared"});
            self.mouth.say(&about(&at, "block_withdraw", why));
        }
        Some((talk.id.clone(), talk.name.clone(), self.mouth.flush()))
    }

    /// Take one line from phux.
    pub fn hear(&mut self, line: &str) -> Vec<String> {
        let message: Value = serde_json::from_str(line).unwrap_or_default();
        self.take(&message);
        self.mouth.flush()
    }

    fn take(&mut self, message: &Value) {
        let request = &message["request"];
        let answer = match message["type"].as_str().unwrap_or_default() {
            "creator_ready" => return self.ready(message),
            "block_announced" => return self.announced(message),
            "block_released" => {
                let external = message["external"].clone();
                let mut talks = self.talks.iter();
                if let Some(n) = talks.position(|talk| external == json!(talk.id)) {
                    self.announce(n);
                }
                return;
            }
            "block_closed" => return self.closed(message),
            "block_answer" => return self.answer(message),
            "block_stop" => return self.stop(message),
            "credit" => return self.mouth.fill(&message["bytes"]),
            "block_read" | "block_call" => {
                let answer = match self.asked(message) {
                    Ok(result) => json!({"ok": result}),
                    Err(why) => json!({"failed": {"refused": {"why": why}}}),
                };
                json!({"type": "block_result", "request": request, "answer": answer})
            }
            "block_input" if !message["input"]["operation"].is_null() => {
                let why = json!({"refused": {"why": "write with tell"}});
                let operation = &message["input"]["operation"];
                let more = json!({"operation": operation, "verdict": why});
                about(message, "input_taken", more)
            }
            "block_start" => {
                let at = json!({
                    "block": message["start"]["block"]["block"],
                    "run": message["start"]["run"],
                    "generation": message["generation"],
                });
                let failed = json!({"stage": "open", "why": "conversations begin at Acme"});
                about(&at, "block_failed", json!({"failed": failed}))
            }
            "review_start" => json!({
                "type": "start_review", "request": request,
                "answer": {"failed": {"why": "conversations begin at Acme"}},
            }),
            "block_view" => json!({
                "type": "block_cut", "request": request, "answer": {"failed": "no_format"},
            }),
            "block_save" => json!({
                "type": "block_saved", "request": request, "answer": {"ok": null},
            }),
            // What a resumed run came to is said again when it is announced.
            "creator_replaced" => {
                self.replaced = true;
                return;
            }
            "block_input" | "block_resize" | "block_watched" | "run_answered"
            | "creator_refused" | "refused" | "unsupported" => return,
            what => json!({"type": "unsupported", "what": what, "request": request}),
        };
        self.mouth.say(&answer);
    }

    /// Take back what phux has it down for, then say everything there is.
    fn ready(&mut self, ready: &Value) {
        self.proof = ready["proof"].clone();
        self.generation = ready["generation"].clone();
        self.mouth.fill(&ready["limits"]["credit"]);
        for run in ready["runs"].as_array().into_iter().flatten() {
            let held = self
                .talks
                .iter()
                .any(|talk| run["external"] == json!(talk.id) && !talk.closed && !talk.private);
            if held {
                let at = json!({
                    "block": run["block"]["block"], "run": run["run"],
                    "generation": self.generation,
                });
                self.mouth.say(&about(&at, "run_resumed", json!({})));
            }
        }
        for n in 0..self.talks.len() {
            self.announce(n);
        }
        self.mouth
            .say(&json!({"type": "list_done", "generation": self.generation}));
    }

    /// Say that a conversation exists, or that phux must forget it.
    fn announce(&mut self, n: usize) {
        let talk = &self.talks[n];
        if talk.private {
            self.mouth.say(&json!({
                "type": "block_withdraw_external", "generation": self.generation,
                "external": talk.id, "why": "not_shared",
            }));
            return;
        }
        let announce = json!({
            "external": talk.id,
            "flavor": "conversation",
            "name": talk.name,
            "started_by": person(&talk.members[0]),
            "acts_for": "shared",
            "status": talk.status(),
        });
        self.mouth.say(&json!({
            "type": "block_announce", "generation": self.generation, "announce": announce,
        }));
    }

    fn announced(&mut self, message: &Value) {
        let mut talks = self.talks.iter();
        let Some(n) = talks.position(|talk| message["external"] == json!(talk.id)) else {
            return;
        };
        let answer = &message["answer"]["ok"];
        self.talks[n].closed = answer.get("closed_here").is_some();
        let Some(known) = answer.get("new").or_else(|| answer.get("known")) else {
            return;
        };
        self.talks[n].at = Some(json!({
            "block": known["block"]["block"], "run": known["run"],
            "generation": self.generation,
        }));
        // What a later run would need. Here it is only a draft with the name.
        let draft =
            json!({"format": "acme.draft/1", "bytes": STANDARD.encode(&self.talks[n].name)});
        self.say(n, "block_keep", json!({"saved": draft}));
        // What phux has already it need not hear again.
        let has = known["logs"]["events"].as_u64().unwrap_or_default();
        self.show_from(n, usize::try_from(has).unwrap_or_default());
        if let Some(ask) = self.talks[n].question.clone() {
            self.say(n, "block_ask", ask);
        }
    }

    /// Someone closed it in phux. It goes on at Acme, and phux is told so.
    /// Nothing about it is a secret, so phux may remember its name.
    fn closed(&mut self, message: &Value) {
        let ours = self.talks.iter_mut().find(|talk| talk.is_at(message));
        let answer = ours.map_or_else(
            || about(message, "block_lost", json!({})),
            |talk| {
                talk.closed = true;
                talk.at = None;
                about(message, "block_withdraw", json!({"why": "archived"}))
            },
        );
        self.mouth.say(&answer);
    }

    /// Say everything in a conversation from the `from`th thing on.
    fn show_from(&mut self, n: usize, from: usize) {
        for at in from..self.talks[n].said.len() {
            let said = &self.talks[n].said[at];
            let text = if said.private { "" } else { &said.text };
            let item = json!({"record": {
                "kind": "said",
                "source_seq": at + 1,
                "by": person(&said.by),
                "withheld": said.private,
                "body": STANDARD.encode(text),
            }});
            self.say(n, "block_output", json!({"output": "events", "item": item}));
        }
        let now = json!({"said": self.talks[n].said.len()}).to_string();
        let item = json!({"snapshot": {"format": "acme.now/1", "body": STANDARD.encode(&now)}});
        self.say(n, "block_output", json!({"output": "now", "item": item}));
    }

    /// Say something about a conversation, if phux shows it.
    fn say(&mut self, n: usize, what: &str, more: Value) {
        if let Some(at) = &self.talks[n].at {
            self.mouth.say(&about(at, what, more));
        }
    }

    /// Use a method for whoever asks, if they may.
    fn asked(&mut self, message: &Value) -> Result<Value, String> {
        let call = &message["call"];
        let who = self.who(&call["from"]).ok_or("Acme does not know you")?;
        let method = call["method"].as_str().unwrap_or_default();
        if message["of"].is_null() {
            let mine = self.talks.iter().filter(|talk| talk.members.contains(&who));
            let names: Vec<_> = mine.map(|talk| talk.name.clone()).collect();
            return match method {
                "conversations" => Ok(text(&names.join("\n"))),
                _ => Err("no such method".to_owned()),
            };
        }
        let mut talks = self.talks.iter();
        let n = talks.position(|talk| talk.is_at(&message["of"]));
        let n = n.ok_or("no such conversation")?;
        if !self.talks[n].members.contains(&who) {
            return Err(format!("{who} is not in that conversation"));
        }
        match method {
            "members" => Ok(text(&self.talks[n].members.join("\n"))),
            TELL => {
                let operation = call["operation"].as_str().unwrap_or_default().to_owned();
                if let Some(first) = self.done.get(&operation) {
                    return Ok(first.clone());
                }
                let told = self.tell(n, &who, &call["args"])?;
                self.done.insert(operation, told.clone());
                Ok(told)
            }
            _ => Err("no such method".to_owned()),
        }
    }

    /// Whom of its own people phux speaks for. Only what phux checked itself
    /// counts, and only for someone who linked their account.
    fn who(&self, from: &Value) -> Option<String> {
        let party = &from["party"];
        let owner = party["principal"] == "owner" && from["evidence"] == "issued";
        if owner {
            return Some("alice".to_owned());
        }
        let outside = &party["outside"];
        let vouched = from["evidence"]["vouched"]["by"] == NAME && outside["creator"] == NAME;
        let id = outside["id"].as_str().filter(|_| vouched)?;
        let known = self
            .talks
            .iter()
            .any(|talk| talk.members.iter().any(|m| m == id));
        known.then(|| id.to_owned())
    }

    fn tell(&mut self, n: usize, who: &str, args: &Value) -> Result<Value, String> {
        let bytes = args["bytes"]
            .as_str()
            .and_then(|text| STANDARD.decode(text).ok());
        let tell: Value = bytes
            .filter(|_| args["format"] == TELL)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or("not a message")?;
        let words = tell["text"].as_str().ok_or("not a message")?;
        let from = self.talks[n].said.len();
        self.talks[n].say(who, words);
        self.talks[n].say("helper", "Noted.");
        self.show_from(n, from);
        if words.contains('@') {
            let body = text(words);
            self.say(n, "block_event", json!({"name": "mentioned", "body": body}));
        }
        if words.starts_with("ask") && self.talks[n].question.is_none() {
            let ask = question(from, words);
            self.talks[n].question = Some(ask.clone());
            self.say(n, "block_ask", ask);
            let status = self.talks[n].status();
            self.say(n, "block_status", status);
        }
        Ok(json!({"format": "phux.told/1", "bytes": STANDARD.encode("\"accepted\"")}))
    }

    fn answer(&mut self, message: &Value) {
        let answer = &message["answer"];
        let operation = answer["operation"].as_str().unwrap_or_default().to_owned();
        let first = self.done.get(&operation).cloned();
        let verdict = first.unwrap_or_else(|| self.answered(message));
        self.done.insert(operation, verdict.clone());
        let more = json!({
            "ask": answer["ask"], "operation": answer["operation"], "verdict": verdict,
        });
        self.mouth.say(&about(message, "answer_taken", more));
    }

    /// Only a person of its own may answer, and only one of them.
    fn answered(&mut self, message: &Value) -> Value {
        let answer = &message["answer"];
        let who = self.who(&answer["by"]);
        let mut talks = self.talks.iter();
        let Some(n) = talks.position(|talk| talk.is_at(message)) else {
            return json!("too_late");
        };
        let Some(ask) = &self.talks[n].question else {
            return json!("too_late");
        };
        if ask["id"] != answer["ask"] {
            return json!("too_late");
        }
        let member = who.filter(|who| self.talks[n].members.contains(who));
        let Some(who) = member else {
            return json!({"refused": {"why": "not someone in this conversation"}});
        };
        let chosen = &answer["reply"]["choice"]["chosen"][0];
        if ask["revision"] != answer["revision"] || chosen.is_null() {
            return json!({"refused": {"why": "that is not what was asked"}});
        }
        let words = format!("I choose {}.", chosen.as_str().unwrap_or_default());
        self.talks[n].question = None;
        let from = self.talks[n].said.len();
        self.talks[n].say(&who, &words);
        self.show_from(n, from);
        let status = self.talks[n].status();
        self.say(n, "block_status", status);
        json!("taken")
    }

    /// Phux asked for it to end, so the conversation is archived.
    fn stop(&mut self, message: &Value) {
        let mut talks = self.talks.iter();
        let Some(n) = talks.position(|talk| talk.is_at(message)) else {
            return;
        };
        self.talks.remove(n);
        let outcome = json!({"outcome": {"finished": {"ok": true}}});
        self.mouth.say(&about(message, "block_ended", outcome));
    }
}
