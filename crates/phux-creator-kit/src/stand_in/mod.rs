//! A creator phux does not own.
//!
//! `acme.campfire` is a small chat service that was running before phux and
//! goes on without it. This is what its author would write from the message
//! list alone: it uses no phux type, and a test keeps it that way. If the
//! messages change shape, this breaks, and so would every program like it.
//!
//! Several people use it. Alice is in both conversations and has linked her
//! account to the phux owner; Bob is in one. Whoever asks through phux is
//! checked here, on every request: phux letting someone in says nothing
//! about who may read Alice's taxes.
//!
//! It is plain state: a line in, lines out. Whoever carries the lines may
//! drop them at any moment, and it is never told.

mod declaration;
mod talk;

use std::collections::{BTreeMap, VecDeque};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use declaration::declaration;
use talk::{Talk, about, person, question, text};

/// The name it is installed under.
pub const NAME: &str = "acme.campfire";

const TELL: &str = "phux.tell/1";

/// The service, and its end of a connection to phux.
#[derive(Debug, Clone)]
pub struct StandIn {
    talks: Vec<Talk>,
    /// The last registration phux gave it.
    last: Option<u64>,
    /// Bytes of output it may still send.
    credit: u64,
    /// Output waiting for credit.
    waiting: VecDeque<(u64, Value)>,
    /// What each named request got, so a repeat gets the same.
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
            at: None,
        };
        let mut service = Self {
            talks: vec![
                talk("c-1", "Release plan", &["alice", "bob"]),
                talk("c-2", "Alice's taxes", &["alice"]),
            ],
            last: None,
            credit: 0,
            waiting: VecDeque::new(),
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
            last: json["last"].as_u64(),
            credit: 0,
            waiting: VecDeque::new(),
            done: done.into_iter().collect(),
        }
    }

    /// Everything it must not forget. Written before it says anything, so it
    /// never promised what it does not remember.
    #[must_use]
    pub fn saved(&self) -> String {
        let talks: Vec<_> = self.talks.iter().map(Talk::save).collect();
        json!({"talks": talks, "last": self.last, "done": self.done}).to_string()
    }

    /// A new connection to phux. The old one is gone, and whatever was on
    /// its way with it.
    pub fn connect(&mut self) -> Vec<String> {
        self.credit = 0;
        self.waiting.clear();
        for talk in &mut self.talks {
            talk.at = None;
        }
        let register = json!({
            "type": "creator_register",
            "declaration": declaration(),
            "last": self.last,
        });
        vec![register.to_string()]
    }

    /// Alice writes in every conversation, from her own phone.
    pub fn stir(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for n in 0..self.talks.len() {
            self.talks[n].say("alice", "Good morning.");
            self.show_from(n, self.talks[n].said.len() - 1);
            self.flush(&mut out);
        }
        out
    }

    /// Take one line from phux.
    pub fn hear(&mut self, line: &str) -> Vec<String> {
        let message: Value = serde_json::from_str(line).unwrap_or_default();
        let mut out = Vec::new();
        self.take(&message, &mut out);
        self.flush(&mut out);
        out
    }

    fn take(&mut self, message: &Value, out: &mut Vec<String>) {
        let request = &message["request"];
        let mut say = |message: Value| out.push(message.to_string());
        match message["type"].as_str().unwrap_or_default() {
            "creator_ready" => self.ready(message, out),
            "block_announced" => self.announced(message),
            "block_closed" => {
                if let Some(talk) = self.talk_mut(message) {
                    talk.closed = true;
                    talk.at = None;
                }
            }
            "block_read" | "block_call" => {
                let answer = match self.asked(message, out) {
                    Ok(result) => json!({"ok": result}),
                    Err(why) => json!({"failed": {"refused": {"why": why}}}),
                };
                let result = json!({"type": "block_result", "request": request, "answer": answer});
                out.push(result.to_string());
            }
            "block_answer" => self.answer(message, out),
            "credit" => self.credit += message["bytes"].as_u64().unwrap_or_default(),
            "block_stop" => self.stop(message, out),
            "block_input" => {
                let operation = &message["input"]["operation"];
                if !operation.is_null() {
                    let why = json!({"refused": {"why": "write with tell"}});
                    let more = json!({"operation": operation, "verdict": why});
                    say(about(message, "input_taken", more));
                }
            }
            "block_start" => {
                let start = &message["start"];
                let at = json!({
                    "block": start["block"]["block"],
                    "run": start["run"],
                    "generation": message["generation"],
                });
                let failed = json!({"stage": "open", "why": "conversations begin at Acme"});
                say(about(&at, "block_failed", json!({"failed": failed})));
            }
            "review_start" => say(json!({
                "type": "start_review", "request": request,
                "answer": {"failed": {"why": "conversations begin at Acme"}},
            })),
            "block_view" => say(json!({
                "type": "block_cut", "request": request, "answer": {"failed": "no_format"},
            })),
            "block_save" => say(json!({
                "type": "block_saved", "request": request, "answer": {"ok": null},
            })),
            "block_resize" | "creator_refused" | "refused" | "unsupported" => {}
            what => say(json!({"type": "unsupported", "what": what, "request": request})),
        }
    }

    /// Take back what phux has it down for, then say everything there is.
    fn ready(&mut self, ready: &Value, out: &mut Vec<String>) {
        self.last = ready["generation"].as_u64();
        self.credit = ready["limits"]["output"].as_u64().unwrap_or_default();
        for run in ready["runs"].as_array().into_iter().flatten() {
            let held = self
                .talks
                .iter()
                .any(|talk| run["external"] == json!(talk.id) && !talk.closed);
            if held {
                let at = json!({
                    "block": run["block"]["block"], "run": run["run"], "generation": self.last,
                });
                out.push(about(&at, "run_resumed", json!({})).to_string());
            }
        }
        for talk in &self.talks {
            let announce = json!({
                "external": talk.id,
                "flavor": "conversation",
                "name": talk.name,
                "started_by": person(&talk.members[0]),
                "acts_for": "shared",
                "status": talk.status(),
            });
            let message = json!({
                "type": "block_announce", "generation": self.last, "announce": announce,
            });
            out.push(message.to_string());
        }
        out.push(json!({"type": "list_done", "generation": self.last}).to_string());
    }

    fn announced(&mut self, message: &Value) {
        let generation = self.last;
        let mut talks = self.talks.iter().enumerate();
        let Some((n, _)) = talks.find(|(_, talk)| message["external"] == json!(talk.id)) else {
            return;
        };
        let answer = &message["answer"]["ok"];
        self.talks[n].closed = answer.get("closed_here").is_some();
        let Some(known) = answer.get("new").or_else(|| answer.get("known")) else {
            return;
        };
        self.talks[n].at = Some(json!({
            "block": known["block"]["block"], "run": known["run"], "generation": generation,
        }));
        // Whatever arrived before carries the same numbers and is ignored.
        self.show_from(n, 0);
        if let Some(ask) = self.talks[n].question.clone() {
            self.queue(n, "block_ask", ask, 0);
        }
    }

    /// Queue everything said in a conversation from the `from`th thing on.
    fn show_from(&mut self, n: usize, from: usize) {
        for at in from..self.talks[n].said.len() {
            let said = &self.talks[n].said[at];
            let text = if said.private { "" } else { &said.text };
            let cost = text.len() as u64;
            let item = json!({"record": {
                "kind": "said",
                "source_seq": at + 1,
                "by": person(&said.by),
                "withheld": said.private,
                "body": STANDARD.encode(text),
            }});
            self.queue(
                n,
                "block_output",
                json!({"output": "events", "item": item}),
                cost,
            );
        }
        let now = json!({"said": self.talks[n].said.len()}).to_string();
        let item = json!({"snapshot": {"format": "acme.now/1", "body": STANDARD.encode(&now)}});
        let cost = now.len() as u64;
        self.queue(
            n,
            "block_output",
            json!({"output": "now", "item": item}),
            cost,
        );
    }

    fn queue(&mut self, n: usize, what: &str, more: Value, cost: u64) {
        if let Some(at) = &self.talks[n].at {
            self.waiting.push_back((cost, about(at, what, more)));
        }
    }

    fn flush(&mut self, out: &mut Vec<String>) {
        while let Some((cost, _)) = self.waiting.front() {
            let Some(left) = self.credit.checked_sub(*cost) else {
                return;
            };
            self.credit = left;
            let next = self.waiting.pop_front();
            out.extend(next.map(|(_, message)| message.to_string()));
        }
    }

    fn talk_mut(&mut self, at: &Value) -> Option<&mut Talk> {
        self.talks.iter_mut().find(|talk| talk.is_at(at))
    }

    /// Use a method for whoever asks, if they may.
    fn asked(&mut self, message: &Value, out: &mut Vec<String>) -> Result<Value, String> {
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
                let told = self.tell(n, &who, &call["args"], out)?;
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

    fn tell(
        &mut self,
        n: usize,
        who: &str,
        args: &Value,
        out: &mut Vec<String>,
    ) -> Result<Value, String> {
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
            self.queue(
                n,
                "block_event",
                json!({"name": "mentioned", "body": body}),
                0,
            );
        }
        if words.starts_with("ask") && self.talks[n].question.is_none() {
            let ask = question(from, words);
            self.talks[n].question = Some(ask.clone());
            self.queue(n, "block_ask", ask, 0);
            let status = self.talks[n].status();
            self.queue(n, "block_status", status, 0);
        }
        self.flush(out);
        Ok(json!({"format": "phux.told/1", "bytes": STANDARD.encode("\"accepted\"")}))
    }

    fn answer(&mut self, message: &Value, out: &mut Vec<String>) {
        let answer = &message["answer"];
        let operation = answer["operation"].as_str().unwrap_or_default().to_owned();
        let first = self.done.get(&operation).cloned();
        let verdict = first.unwrap_or_else(|| self.answered(message));
        self.done.insert(operation, verdict.clone());
        let more = json!({
            "ask": answer["ask"], "operation": answer["operation"], "verdict": verdict,
        });
        out.push(about(message, "answer_taken", more).to_string());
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
        self.queue(n, "block_status", status, 0);
        json!("taken")
    }

    /// Phux asked for it to end, so the conversation is archived.
    fn stop(&mut self, message: &Value, out: &mut Vec<String>) {
        let mut talks = self.talks.iter();
        let Some(n) = talks.position(|talk| talk.is_at(message)) else {
            return;
        };
        self.talks.remove(n);
        self.waiting
            .retain(|(_, waiting)| waiting["block"] != message["block"]);
        let outcome = json!({"finished": {"ok": true}});
        out.push(about(message, "block_ended", json!({"outcome": outcome})).to_string());
    }
}
