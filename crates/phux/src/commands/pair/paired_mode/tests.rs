//! Tests for turning paired mode on from `phux pair`.

use super::*;

fn live(wss: Option<&str>, quic: Option<&str>) -> LiveListeners {
    LiveListeners {
        wss: wss.map(str::to_owned),
        quic: quic.map(str::to_owned),
    }
}

/// The prompt is one question, defaulting to no. `y` and `yes` accept;
/// anything else, including an empty line, declines.
#[test]
fn the_paired_mode_prompt_defaults_to_no() {
    assert!(!PAIRED_MODE_PROMPT.contains('\n'));
    assert!(PAIRED_MODE_PROMPT.ends_with("[y/N] "));
    assert!(is_affirmative("y"));
    assert!(is_affirmative(" YES "));
    assert!(!is_affirmative("n"));
    assert!(!is_affirmative(""));
    assert!(!is_affirmative("yep"));

    let mut prompt = ScriptedPrompt::terminal(Some("y\n"));
    assert!(accept_paired_mode(false, false, &mut prompt));
    assert_eq!((prompt.prompted, prompt.reads), (1, 1));

    prompt.answer = Some("\n".to_owned());
    assert!(!accept_paired_mode(false, false, &mut prompt));
    prompt.answer = Some("n\n".to_owned());
    assert!(!accept_paired_mode(false, false, &mut prompt));
    prompt.answer = None;
    assert!(!accept_paired_mode(false, false, &mut prompt));

    prompt.interactive = false;
    prompt.answer = Some("y\n".to_owned());
    assert!(!accept_paired_mode(false, false, &mut prompt));
    assert_eq!(
        (prompt.prompted, prompt.reads),
        (4, 4),
        "a non-interactive run must not ask"
    );

    assert!(accept_paired_mode(true, false, &mut prompt));
    assert_eq!(
        (prompt.prompted, prompt.reads),
        (4, 4),
        "--enable must not ask"
    );
}

#[test]
fn a_bound_listener_is_left_alone() {
    let mut prompt = ScriptedPrompt::silent();
    let mut setup = ScriptedSetup::unbound(None);
    setup.queries.clear();
    setup
        .queries
        .push_back(Ok(live(Some("100.64.0.2:8787"), Some("100.64.0.2:8788"))));
    let socket = Path::new("/run/phux.sock");
    let found =
        ensure_remote_listener(socket, true, false, &mut prompt, &mut setup).expect("bound");
    assert_eq!(
        found,
        live(Some("100.64.0.2:8787"), Some("100.64.0.2:8788"))
    );
    assert_eq!(prompt.prompted, 0);
    assert!(!setup.wrote && !setup.rebound);
    assert_eq!(setup.mode_reads, 0);
}

#[test]
fn an_unset_mode_on_a_terminal_writes_paired_mode_only_on_yes() {
    let socket = Path::new("/run/phux.sock");
    for answer in [Some("n\n"), Some("\n"), None] {
        let mut prompt = ScriptedPrompt::terminal(answer);
        let mut setup = ScriptedSetup::unbound(None);
        let err = ensure_remote_listener(socket, false, false, &mut prompt, &mut setup)
            .expect_err("declined");
        assert_eq!(err, mode_unset_refusal(socket));
        assert!(!err.contains('\n'), "{err}");
        assert_eq!(prompt.prompted, 1);
        assert!(!setup.wrote && !setup.rebound);
        assert_eq!(setup.queries.len(), 0, "a decline does not ask again");
    }

    let mut prompt = ScriptedPrompt::terminal(Some("y\n"));
    let mut setup = ScriptedSetup::unbound(None);
    setup
        .queries
        .push_back(Ok(live(Some("100.64.0.2:8787"), None)));
    let found =
        ensure_remote_listener(socket, false, false, &mut prompt, &mut setup).expect("accepted");
    assert_eq!(found, live(Some("100.64.0.2:8787"), None));
    assert!(setup.wrote && setup.rebound);
    assert_eq!(prompt.prompted, 1);
}

/// `--json` on a terminal is the non-interactive path: no question, the
/// config stays put, and the refusal names `--enable`. `--enable --json`
/// still writes paired mode and continues.
#[test]
fn json_on_a_terminal_does_not_ask_and_leaves_the_config() {
    let socket = Path::new("/run/phux.sock");
    let mut prompt = ScriptedPrompt::terminal(Some("y\n"));
    let mut setup = ScriptedSetup::unbound(None);
    let err = ensure_remote_listener(socket, false, true, &mut prompt, &mut setup)
        .expect_err("json does not ask");
    assert_eq!(err, mode_unset_refusal(socket));
    assert!(!err.contains('\n'), "{err}");
    assert!(
        err.contains("phux pair --enable") && err.contains("[policy] mode = \"paired\""),
        "{err}"
    );
    assert_eq!((prompt.prompted, prompt.reads), (0, 0));
    assert!(!setup.wrote && !setup.rebound);

    setup.queries.push_back(Err(ListenerQueryError::Unbound {
        disabled: Vec::new(),
    }));
    setup
        .queries
        .push_back(Ok(live(Some("100.64.0.2:8787"), None)));
    let found =
        ensure_remote_listener(socket, true, true, &mut prompt, &mut setup).expect("enable --json");
    assert_eq!(found, live(Some("100.64.0.2:8787"), None));
    assert_eq!((prompt.prompted, prompt.reads), (0, 0));
    assert!(setup.wrote && setup.rebound);
}

/// With no overlay address, paired mode would bind nothing: `--enable`
/// and a terminal both get a refusal naming it, with no prompt, no
/// config write and no restart.
#[test]
fn no_private_address_leaves_the_mode_unset_and_does_not_restart() {
    let socket = Path::new("/run/phux.sock");
    for enable in [true, false] {
        let mut prompt = ScriptedPrompt::terminal(Some("y\n"));
        let mut setup = ScriptedSetup::unbound(None);
        setup.private = false;
        let err = ensure_remote_listener(socket, enable, false, &mut prompt, &mut setup)
            .expect_err("nothing to bind");
        assert_eq!(err, no_private_address_refusal(socket));
        assert!(err.contains(NO_PRIVATE_ADDRESS) && err.contains(NO_BOUND_LISTENER));
        assert!(!err.contains('\n'), "{err}");
        assert_eq!(prompt.prompted, 0);
        assert!(!setup.wrote && !setup.rebound);
    }
}

/// A `--quic` the unset mode refused is something paired mode can bind,
/// so a missing overlay address does not block `--enable`.
#[test]
fn a_refused_explicit_listener_binds_without_a_private_address() {
    let socket = Path::new("/run/phux.sock");
    let mut prompt = ScriptedPrompt::silent();
    let mut setup = ScriptedSetup::unbound(None);
    setup.private = false;
    setup.queries = std::collections::VecDeque::from([
        Err(ListenerQueryError::Unbound {
            disabled: vec!["quic at 127.0.0.1:4433 disabled (policy_mode_refused)".into()],
        }),
        Ok(live(None, Some("127.0.0.1:4433"))),
    ]);
    ensure_remote_listener(socket, true, false, &mut prompt, &mut setup).expect("bound");
    assert!(setup.wrote && setup.rebound);
}

#[test]
fn a_set_mode_with_nothing_bound_names_its_remedy_and_does_not_ask() {
    let socket = Path::new("/run/phux.sock");
    for mode in [
        phux_config::PolicyMode::Paired,
        phux_config::PolicyMode::Local,
    ] {
        let mut prompt = ScriptedPrompt::terminal(Some("y\n"));
        let mut setup = ScriptedSetup::unbound(Some(mode));
        setup.queries.clear();
        setup.queries.push_back(Err(ListenerQueryError::Unbound {
            disabled: vec!["quic at ? disabled (no_overlay_address)".to_owned()],
        }));
        let err = ensure_remote_listener(socket, true, false, &mut prompt, &mut setup)
            .expect_err("mode is set");
        assert!(!err.contains('\n'), "{err}");
        assert!(err.contains("service install --adopt --quic"), "{err}");
        assert!(err.contains("no_overlay_address"), "{err}");
        assert!(!err.contains("phux pair --enable"), "{err}");
        assert_eq!(prompt.prompted, 0);
        assert!(!setup.wrote && !setup.rebound);
    }
}

/// A scripted yes/no. `prompt` records the question and does not print.
struct ScriptedPrompt {
    interactive: bool,
    answer: Option<String>,
    prompted: usize,
    reads: usize,
}

impl ScriptedPrompt {
    fn silent() -> Self {
        Self {
            interactive: false,
            ..Self::terminal(None)
        }
    }

    fn terminal(answer: Option<&str>) -> Self {
        Self {
            interactive: true,
            answer: answer.map(str::to_owned),
            prompted: 0,
            reads: 0,
        }
    }
}

impl ModePrompt for ScriptedPrompt {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn prompt(&mut self) {
        self.prompted += 1;
    }

    fn read_answer(&mut self) -> Option<String> {
        self.reads += 1;
        self.answer.clone()
    }
}

/// A scripted listener report, policy mode, and the two side effects.
struct ScriptedSetup {
    queries: std::collections::VecDeque<Result<LiveListeners, ListenerQueryError>>,
    mode: Option<phux_config::PolicyMode>,
    mode_reads: usize,
    private: bool,
    wrote: bool,
    rebound: bool,
}

impl ScriptedSetup {
    fn unbound(mode: Option<phux_config::PolicyMode>) -> Self {
        let mut queries = std::collections::VecDeque::new();
        queries.push_back(Err(ListenerQueryError::Unbound {
            disabled: Vec::new(),
        }));
        Self {
            queries,
            mode,
            mode_reads: 0,
            private: true,
            wrote: false,
            rebound: false,
        }
    }
}

impl ListenerSetup for ScriptedSetup {
    fn query(&mut self) -> Result<LiveListeners, ListenerQueryError> {
        self.queries.pop_front().expect("a scripted listener query")
    }

    fn policy_mode(&mut self) -> Result<Option<phux_config::PolicyMode>, String> {
        self.mode_reads += 1;
        Ok(self.mode)
    }

    fn has_private_address(&mut self) -> bool {
        self.private
    }

    fn write_paired(&mut self) -> Result<(), String> {
        self.wrote = true;
        Ok(())
    }

    fn rebind(&mut self) -> Result<(), String> {
        self.rebound = true;
        Ok(())
    }
}
