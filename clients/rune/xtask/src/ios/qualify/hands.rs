//! What people do most over protocol 2: make a tab, swipe, copy words, and
//! say yes to what an agent asks. The asking is real: a guest of the lane's
//! own server, whose credential has to ask before it ends something.

use std::fs::{self, File};
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use super::lane::{Env, Lane, copy_private, remove, strings, text};
use super::reports::{HANDS_SIGNAL, require};

/// May look, and has to ask before it ends something.
const ASKS_FIRST: &str = "inventory,observe,?signal,?terminate@global";
/// The tab that the app makes is the lane's second block.
const MADE: &str = "guest/@2";
/// How long the phone has to say yes, in seconds.
const YES_WITHIN: u64 = 60;

impl Lane {
    /// Enroll a guest and note how it dials, in the lane's private config.
    pub(crate) fn let_guest_in(&mut self, env: &Env, address: &str) -> Result<()> {
        let at = |name: &str| text(&self.scratch.join(name));
        let (key, csr, cert, token) = (at("g.key"), at("g.csr"), at("g.pem"), at("g.token"));
        let phux = text(&self.phux);
        // The Mac's openssl writes the curve out unless told to name it.
        #[rustfmt::skip]
        let request = strings([
            "/usr/bin/openssl", "req", "-new", "-newkey", "ec", "-pkeyopt",
            "ec_paramgen_curve:prime256v1", "-pkeyopt", "ec_param_enc:named_curve",
            "-nodes", "-keyout", &key, "-out", &csr, "-subj", "/CN=guest",
        ]);
        self.run(&request, 30, Some(env))?;
        #[rustfmt::skip]
        let enroll = strings([
            &phux, "workload", "add-key", "--json", "--file", &csr, "--cert-out", &cert,
            "--scope", ASKS_FIRST,
        ]);
        self.run(&enroll, 30, Some(env))?;
        let pair = strings([&phux, "--socket", address, "pair", "--json", "--no-enroll"]);
        let (_, said) = self.quiet(&pair, Some(env), 30)?;
        let said: Value = serde_json::from_str(&said).context("unexpected phux pair output")?;
        let of = |field: &str| said[field].as_str().context("phux pair said too little");
        copy_private(&self.scratch.join("g.token"), of("token")?.as_bytes())?;
        let config = self.scratch.join("config/phux/config.toml");
        let mut config = File::options().append(true).open(config)?;
        writeln!(
            config,
            "[[remote]]\nname = \"guest\"\nendpoint = \"quic://{}\"\ntoken-file = \"{token}\"\n\
             cert-fingerprint = \"{}\"\nclient-cert = \"{cert}\"\nclient-key = \"{key}\"",
            of("quic_addr")?,
            of("cert_fingerprint")?,
        )?;
        // The name of the socket is what says which protocol a phux speaks.
        let mut guest = env.clone();
        guest.insert("PHUX_SOCKET".into(), address.into());
        self.guest = Some(guest);
        Ok(())
    }

    /// Post the signal: the app makes a tab, swipes back, copies a word, and
    /// opens the Inbox. The guest then closes the new tab, which takes until
    /// the phone says yes and fails when it does not.
    pub(crate) fn qualify_hands(&mut self, pid: u32) -> Result<()> {
        let documents = self.documents()?;
        let (hands, answer) = ("rune-hands.json", "rune-answer.json");
        remove(&documents.join(hands))?;
        remove(&documents.join(answer))?;
        remove(&documents.join("rune-hands-step.json"))?;
        let udid = self.owned()?;
        self.simctl(&["spawn", &udid, "notifyutil", "-p", HANDS_SIGNAL])?;
        let missing = "making a tab, swiping and copying were not qualified";
        let report = self.await_scene_report(&documents.join(hands), pid, missing);
        let report = report.with_context(|| self.where_it_stopped(&documents))?;
        fs::copy(documents.join(hands), self.out.join(hands))?;
        let expected = json!({"schema": 1, "tab": "made", "swipe": "went back", "copied": "HANDS"});
        require(&report, &expected, "hands qualification")?;
        self.screenshot("ios-hands.png")?;

        let guest = self.guest.clone().context("no guest was let in")?;
        let close = strings([&text(&self.phux), "kill", "--yes", MADE]);
        let closed = self.run(&close, YES_WITHIN, Some(&guest));
        closed.context("the phone did not say yes to the guest")?;
        self.await_scene_report(&documents.join(answer), pid, "no answer was pressed")?;
        fs::copy(documents.join(answer), self.out.join(answer))?;
        self.require_alive(pid)?;
        self.screenshot("ios-answer.png")
    }

    /// The last step of the app and what the server has, for the failure.
    fn where_it_stopped(&mut self, documents: &Path) -> String {
        let name = "rune-hands-step.json";
        drop(fs::copy(documents.join(name), self.out.join(name)));
        let step = fs::read_to_string(documents.join(name)).unwrap_or_else(|why| why.to_string());
        let list = strings([&text(&self.phux), "ls", "--json", "--remote", "guest"]);
        let guest = self.guest.clone();
        let there = self.run(&list, 10, guest.as_ref());
        let there = there.unwrap_or_else(|why| format!("{why:#}"));
        format!("the app stopped at {step}; the server has {there}")
    }
}
