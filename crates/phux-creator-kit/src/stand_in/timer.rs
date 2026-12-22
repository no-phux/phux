//! A runner of small jobs.
//!
//! It writes down the block and run of a job before it starts it. So a start
//! that is asked for twice, because the first answer was lost, runs once.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::mouth::Mouth;
use super::talk::{about, text};

/// The name it is installed under.
pub const NAME: &str = "acme.timer";

const OPTIONS: &str = "acme.timer/1";

/// The runner, and its end of a connection to phux.
#[derive(Debug, Clone, Default)]
pub struct Timer {
    jobs: Vec<Job>,
    /// How many jobs it ever started.
    began: usize,
    proof: Value,
    generation: Value,
    mouth: Mouth,
    replaced: bool,
}

#[derive(Debug, Clone)]
struct Job {
    block: Value,
    run: Value,
    label: String,
    laps: Vec<String>,
    /// The laps that were asked for by name, and what each got.
    done: Value,
    /// How it ended, once it has.
    ended: Value,
}

impl Timer {
    /// Go on from what [`Self::saved`] wrote. Anything else starts it anew.
    #[must_use]
    pub fn load(saved: &str) -> Self {
        let json: Value = serde_json::from_str(saved).unwrap_or_default();
        let jobs = json["jobs"].as_array().into_iter().flatten();
        let laps = |job: &Value| {
            let laps = job["laps"].as_array().into_iter().flatten();
            laps.map(|lap| lap.as_str().unwrap_or_default().to_owned())
                .collect()
        };
        let jobs = jobs.map(|job| Job {
            block: job["block"].clone(),
            run: job["run"].clone(),
            label: job["label"].as_str().unwrap_or_default().to_owned(),
            laps: laps(job),
            done: job["done"].clone(),
            ended: job["ended"].clone(),
        });
        let began = json["began"].as_u64().unwrap_or_default();
        Self {
            jobs: jobs.collect(),
            began: usize::try_from(began).unwrap_or_default(),
            proof: json["proof"].clone(),
            ..Self::default()
        }
    }

    /// Everything it must not forget, written before it says anything.
    #[must_use]
    pub fn saved(&self) -> String {
        let jobs: Vec<_> = self
            .jobs
            .iter()
            .map(|job| {
                json!({
                    "block": job.block, "run": job.run, "label": job.label,
                    "laps": job.laps, "done": job.done, "ended": job.ended,
                })
            })
            .collect();
        json!({"jobs": jobs, "began": self.began, "proof": self.proof}).to_string()
    }

    /// How many jobs it ever started.
    #[must_use]
    pub const fn began(&self) -> usize {
        self.began
    }

    /// How many of them still run.
    #[must_use]
    pub fn running(&self) -> usize {
        self.jobs.iter().filter(|job| job.runs()).count()
    }

    /// A new connection to phux.
    pub fn connect(&mut self) -> Vec<String> {
        self.mouth = Mouth::default();
        let register = json!({
            "type": "creator_register", "declaration": declaration(), "proof": self.proof,
        });
        vec![register.to_string()]
    }

    /// Whether it would connect again if the connection broke.
    #[must_use]
    pub const fn redials(&self) -> bool {
        !self.replaced
    }

    /// Every job finishes a lap by itself.
    pub fn stir(&mut self) -> Vec<String> {
        for n in 0..self.jobs.len() {
            if self.jobs[n].runs() {
                self.lap(n, "by itself");
            }
        }
        self.mouth.flush()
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
            "run_answered" => return self.resumed(message),
            "credit" => return self.mouth.fill(&message["bytes"]),
            "block_released" => {
                let job = self.jobs.iter().find(|job| job.is(message) && job.runs());
                let Some(job) = job else { return };
                about(&self.at(job), "run_resumed", json!({}))
            }
            "block_start" => self.start(message),
            "block_stop" | "block_closed" => {
                let how = &message["how"];
                let how = if how.is_null() {
                    &message["gone"]["how"]
                } else {
                    how
                };
                let outcome = if *how == "now" {
                    json!({"signaled": {"signal": 9}})
                } else {
                    json!({"finished": {"ok": false}})
                };
                match self.job(message) {
                    Some(n) => {
                        self.jobs[n].ended = outcome.clone();
                        about(message, "block_ended", json!({"outcome": outcome}))
                    }
                    None if message["type"] == "block_closed" => {
                        about(message, "block_lost", json!({}))
                    }
                    None => return,
                }
            }
            "review_start" => {
                let answer = if message["saved"]["format"] == OPTIONS {
                    json!({"ok": {
                        "options": message["saved"],
                        "summary": {"argv": ["timer"]},
                        "needs_owner": false,
                    }})
                } else {
                    json!({"failed": {"why": "not a timer"}})
                };
                json!({"type": "start_review", "request": request, "answer": answer})
            }
            "block_read" | "block_call" => {
                let answer = match self.asked(message) {
                    Ok(result) => json!({"ok": result}),
                    Err(why) => json!({"failed": {"refused": {"why": why}}}),
                };
                json!({"type": "block_result", "request": request, "answer": answer})
            }
            "block_save" => {
                let saved = self.job(message).map(
                    |n| json!({"format": OPTIONS, "bytes": STANDARD.encode(&self.jobs[n].label)}),
                );
                json!({"type": "block_saved", "request": request, "answer": {"ok": saved}})
            }
            "block_view" => json!({
                "type": "block_cut", "request": request, "answer": {"failed": "no_format"},
            }),
            "block_answer" => {
                let answer = &message["answer"];
                let more = json!({
                    "ask": answer["ask"], "operation": answer["operation"],
                    "verdict": "too_late",
                });
                about(message, "answer_taken", more)
            }
            "block_input" | "block_resize" | "block_announced" | "creator_refused" | "refused"
            | "unsupported" => return,
            "creator_replaced" => {
                self.replaced = true;
                return;
            }
            what => json!({"type": "unsupported", "what": what, "request": request}),
        };
        self.mouth.say(&answer);
    }

    /// Ask for every job it still has, whether or not phux offers it: one
    /// that was closed meanwhile must hear so. One that phux offers and that
    /// is over ended without phux knowing, so it is said again.
    fn ready(&mut self, ready: &Value) {
        self.proof = ready["proof"].clone();
        self.generation = ready["generation"].clone();
        self.mouth.fill(&ready["limits"]["credit"]);
        for job in self.jobs.iter().filter(|job| job.runs()) {
            self.mouth
                .say(&about(&self.at(job), "run_resumed", json!({})));
        }
        for run in ready["runs"].as_array().into_iter().flatten() {
            let at = json!({"block": run["block"]["block"], "run": run["run"]});
            let mut jobs = self.jobs.iter();
            if let Some(job) = jobs.find(|job| job.is(&at) && !job.runs()) {
                let at = self.at(job);
                let outcome = json!({"outcome": job.ended});
                self.mouth.say(&about(&at, "run_resumed", json!({})));
                self.mouth.say(&about(&at, "block_ended", outcome));
            }
        }
        self.mouth
            .say(&json!({"type": "list_done", "generation": self.generation}));
    }

    fn resumed(&mut self, message: &Value) {
        let Some(n) = self.job(message) else { return };
        let kept = &message["answer"]["kept"];
        if kept.is_object() {
            let has = kept["logs"]["log"].as_u64().unwrap_or_default();
            self.show_from(n, usize::try_from(has).unwrap_or_default());
        } else if message["answer"] == "over" {
            self.jobs[n].ended = json!("unobserved");
        }
    }

    fn start(&mut self, message: &Value) -> Value {
        let start = &message["start"];
        let job = Job {
            block: start["block"]["block"].clone(),
            run: start["run"].clone(),
            label: String::new(),
            laps: Vec::new(),
            done: json!({}),
            ended: Value::Null,
        };
        let at = json!({
            "block": job.block, "run": job.run, "generation": message["generation"],
        });
        if start["options"]["format"] != OPTIONS {
            let failed = json!({"stage": "options", "why": "not a timer"});
            return about(&at, "block_failed", json!({"failed": failed}));
        }
        if self.job(&at).is_none() {
            let bytes = start["options"]["bytes"].as_str();
            let bytes = bytes.and_then(|text| STANDARD.decode(text).ok());
            let label = String::from_utf8(bytes.unwrap_or_default());
            self.jobs.push(Job {
                label: label.unwrap_or_default(),
                ..job
            });
            self.began += 1;
        }
        about(&at, "block_started", json!({}))
    }

    fn asked(&mut self, message: &Value) -> Result<Value, String> {
        let call = &message["call"];
        let method = call["method"].as_str().unwrap_or_default();
        if message["of"].is_null() {
            return match method {
                "running" => Ok(text(&self.running().to_string())),
                _ => Err("no such method".to_owned()),
            };
        }
        let n = self.job(&message["of"]).ok_or("no such job")?;
        match method {
            "laps" => Ok(text(&self.jobs[n].laps.len().to_string())),
            "lap" => {
                let operation = call["operation"].as_str().unwrap_or_default().to_owned();
                if self.jobs[n].done[&operation].is_null() {
                    self.lap(n, "by hand");
                    self.jobs[n].done[&operation] = json!(self.jobs[n].laps.len());
                }
                Ok(text(&self.jobs[n].done[&operation].to_string()))
            }
            _ => Err("no such method".to_owned()),
        }
    }

    fn lap(&mut self, n: usize, how: &str) {
        self.jobs[n].laps.push(how.to_owned());
        self.show_from(n, self.jobs[n].laps.len() - 1);
    }

    fn show_from(&mut self, n: usize, from: usize) {
        let job = &self.jobs[n];
        for (at, lap) in job.laps.iter().enumerate().skip(from) {
            let item = json!({"record": {
                "kind": "lap", "source_seq": at + 1, "body": STANDARD.encode(lap),
            }});
            let more = json!({"output": "log", "item": item});
            self.mouth.say(&about(&self.at(job), "block_output", more));
        }
    }

    fn at(&self, job: &Job) -> Value {
        json!({"block": job.block, "run": job.run, "generation": self.generation})
    }

    /// The running job a message is about, if it is for this registration.
    fn job(&self, at: &Value) -> Option<usize> {
        let mut jobs = self.jobs.iter();
        let job = jobs.position(|job| job.is(at) && job.runs());
        job.filter(|_| at["generation"] == self.generation)
    }
}

impl Job {
    fn runs(&self) -> bool {
        self.ended.is_null()
    }

    fn is(&self, at: &Value) -> bool {
        self.block == at["block"] && self.run == at["run"]
    }
}

fn declaration() -> Value {
    let observe = json!({"verbs": ["observe"]});
    let read = |name: &str| {
        json!({
            "name": name, "effect": "read", "need": observe,
            "repeat": "safe", "timeout_ms": 5000,
        })
    };
    json!({
        "name": NAME,
        "version": "7",
        "contract": 1,
        "flavors": [{
            "name": "countdown",
            "title": "Countdown",
            "options_format": OPTIONS,
            "outputs": [{
                "name": "log", "delivery": "log",
                "formats": ["text/plain"], "watch": observe,
            }],
            "methods": [
                read("laps"),
                {
                    "name": "lap", "effect": "write",
                    "need": {"verbs": ["input"]}, "repeat": "once", "timeout_ms": 5000,
                },
            ],
            "facts": {
                "placeable": true,
                "needs_binding": false,
                "can_be_bound_to": true,
                "can_run_again": true,
                "controllable": false,
                "ends_with": "itself",
                "holds_server": false,
                "converses": false,
            },
        }],
        "methods": [read("running")],
    })
}
