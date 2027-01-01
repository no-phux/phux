// The `--json` contract, swept over every verb that offers the flag: with
// no server, each one either succeeds with JSON on stdout or fails with an
// empty stdout and exactly one JSON error line on stderr whose `exit_code`
// is the process's status. A verb that slips back to prose under `--json`
// fails here by name.

/// Verbs whose `--json` reaches outside the isolated `HOME`, state and
/// config: the init system, the network, or another tool's files.
const SWEEP_SKIP: &[&str] = &[
    "phux service ",
    "phux update",
    "phux omarchy ",
    "phux agent install-",
    "phux agent uninstall-",
    "phux skill",
    "phux setup",
    "phux terminfo host",
];

/// Verdict verbs: their failure is a full report on stdout (`ok: false`),
/// not an error document, by design. `project status` fails for a recipe that
/// nobody approved, or that `project init` in another lane has yet to write.
const REPORTS_ON_FAILURE: &[&str] = &["phux doctor", "phux status", "phux project status"];

/// Public API verbs: they fail with the server's versioned operation error
/// document (`schema_version`, `error.code`, `error.outcome`), which carries
/// no `exit_code`, so `api describe` and `api call` read the same way.
const PUBLIC_API_ERRORS: &[&str] = &["phux api list"];

/// The per-verb ceiling; a verb that dials a dead socket answers in
/// milliseconds, so this only catches a hang.
const SWEEP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// `phux --capabilities --json`'s command paths that offer `--json`, with
/// a value for each required argument their usage line names.
fn json_verbs(env: &SweepEnv) -> Vec<(String, Vec<String>)> {
    let caps = env.command(&["--capabilities", "--json"]).output().expect("run phux");
    let caps: serde_json::Value = serde_json::from_slice(&caps.stdout).expect("capabilities");
    let paths: Vec<String> = caps["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .filter_map(|path| path.as_str().map(str::to_owned))
        .filter(|path| !SWEEP_SKIP.iter().any(|skip| path.starts_with(skip)))
        .collect();
    let mut verbs = Vec::new();
    for path in paths {
        let words: Vec<&str> = path.split_whitespace().skip(1).collect();
        let mut help_args = words.clone();
        help_args.push("--help");
        let help = env.command(&help_args).output().expect("run phux");
        let help = String::from_utf8_lossy(&help.stdout);
        if !help.contains("--json") {
            continue;
        }
        let usage = help
            .lines()
            .find_map(|line| line.strip_prefix("Usage: "))
            .unwrap_or_default();
        let mut argv: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        argv.extend(required_args(usage));
        verbs.push((path, argv));
    }
    verbs
}

/// A placeholder value for every required `<ARG>` or `--flag <VALUE>` in
/// a usage line; optional `[...]` groups are skipped.
fn required_args(usage: &str) -> Vec<String> {
    let mut required = String::new();
    let mut depth = 0_u32;
    for ch in usage.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => required.push(ch),
            _ => {}
        }
    }
    let mut args = Vec::new();
    let mut flag = None;
    for token in required.split_whitespace() {
        if token.starts_with("--") {
            flag = Some(token.to_owned());
            continue;
        }
        let placeholder = token.starts_with('<') && !matches!(token, "<FLAGS>" | "<SUBCOMMAND>");
        if placeholder {
            match flag.take() {
                Some(flag) => args.extend([flag, "1".to_owned()]),
                None => args.push("x".to_owned()),
            }
        } else {
            flag = None;
        }
    }
    args
}

/// An isolated home, state, config and working directory, and a fresh
/// socket nothing listens on for every verb.
///
/// Some verbs start a server on their socket (`new` does), and a
/// work keeper with it. Each leaves a second after it idles, so none
/// outlives the sweep by more, and none holds for ten minutes a pipe
/// another lane's verb is read through. The socket is never shared: a
/// server one verb started would answer every later verb, never idle while
/// they kept dialing it, and hold `phux watch` streaming until the timeout.
struct SweepEnv {
    dir: TempDir,
    sockets: std::sync::atomic::AtomicUsize,
}

/// How long, in seconds, a server or work keeper a swept verb starts may
/// sit idle.
const SWEEP_IDLE_EXIT: &str = "1";

impl SweepEnv {
    fn new() -> Self {
        let dir = TempDir::new().expect("tempdir");
        for sub in ["home", "cwd"] {
            std::fs::create_dir(dir.path().join(sub)).expect("create dir");
        }
        Self { dir, sockets: std::sync::atomic::AtomicUsize::new(0) }
    }

    /// A socket no other verb in this sweep was pointed at: a clean
    /// `ECONNREFUSED`, or a server only this verb started.
    fn private_socket(&self) -> String {
        let n = self.sockets.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = self.dir.path().join(format!("s{n}"));
        std::fs::create_dir(&dir).expect("create socket dir");
        abandoned_socket(&dir)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = phux();
        cmd.env("HOME", self.dir.path().join("home"))
            .env(phux::AUTO_SPAWN_IDLE_ENV, SWEEP_IDLE_EXIT)
            .env("PHUX_WORK_IDLE_EXIT_SECS", SWEEP_IDLE_EXIT)
            // `phux channel` asks GitHub, whose slowness is no finding about phux.
            .env("https_proxy", "http://127.0.0.1:1")
            .current_dir(self.dir.path().join("cwd"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .args(args);
        cmd
    }

    /// Run one verb with `--json` against its own dead socket, killing only
    /// the child this spawned if it outlives [`SWEEP_TIMEOUT`].
    fn run(&self, argv: &[String]) -> Result<std::process::Output, String> {
        let socket = self.private_socket();
        let mut words: Vec<&str> = argv.iter().map(String::as_str).collect();
        words.extend(["--json", "--socket", &socket]);
        let mut child = self.command(&words).spawn().expect("spawn phux");
        let started = std::time::Instant::now();
        loop {
            if child.try_wait().expect("wait").is_some() {
                return Ok(child.wait_with_output().expect("collect"));
            }
            if started.elapsed() > SWEEP_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("still running after {SWEEP_TIMEOUT:?}"));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// What is wrong with one verb's `--json` output, if anything.
fn json_contract_violation(path: &str, out: &std::process::Output) -> Option<String> {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let status = out.status.code()?;
    let parses = |text: &str| {
        serde_json::from_str::<serde_json::Value>(text).is_ok()
            || text
                .lines()
                .all(|line| serde_json::from_str::<serde_json::Value>(line).is_ok())
    };
    let text = stdout.trim();
    // Such a verb may also refuse what it was told, and then it is as any other.
    if status == 0 || (REPORTS_ON_FAILURE.contains(&path) && !text.is_empty()) {
        return (text.is_empty() || !parses(text))
            .then(|| format!("exit {status} without JSON on stdout: {stdout:?}"));
    }
    if !stdout.trim().is_empty() {
        return Some(format!("exit {status} with stdout {stdout:?}"));
    }
    let lines: Vec<&str> = stderr.lines().filter(|line| !line.trim().is_empty()).collect();
    let [line] = lines[..] else {
        return Some(format!("exit {status}: {} stderr lines: {stderr:?}", lines.len()));
    };
    let doc: serde_json::Value = match serde_json::from_str(line) {
        Ok(doc) => doc,
        Err(err) => return Some(format!("exit {status}: stderr is not JSON ({err}): {line}")),
    };
    let coded = doc["error"]["code"].as_str().is_some_and(|code| !code.is_empty());
    let accounted = if PUBLIC_API_ERRORS.contains(&path) {
        doc["schema_version"] == 1 && doc["error"]["outcome"].is_string()
    } else {
        doc["exit_code"] == status
    };
    (!coded || !accounted)
        .then(|| format!("exit {status}: error document out of contract: {line}"))
}

#[test]
fn json_error_contract_holds_for_every_json_verb() {
    let env = SweepEnv::new();
    let verbs = json_verbs(&env);
    assert!(verbs.len() > 150, "found only {} --json verbs", verbs.len());
    let lanes = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = verbs.len().div_ceil(lanes);
    let violations: Vec<String> = std::thread::scope(|scope| {
        // Every lane starts before any is joined, so the collect is the point.
        #[allow(clippy::needless_collect, reason = "start every lane before joining one")]
        let handles: Vec<_> = verbs
            .chunks(chunk)
            .map(|verbs| {
                let env = &env;
                scope.spawn(move || {
                    verbs
                        .iter()
                        .filter_map(|(path, argv)| {
                            let why = match env.run(argv) {
                                Ok(out) => json_contract_violation(path, &out)?,
                                Err(why) => why,
                            };
                            Some(format!("{path} ({}): {why}", argv.join(" ")))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("sweep lane"))
            .collect()
    });
    assert!(violations.is_empty(), "--json out of contract:\n{}", violations.join("\n"));
}

#[test]
fn usage_lines_yield_a_value_for_each_required_argument() {
    assert_eq!(
        required_args("phux agent question-receipt --question-json <JSON> --operation-id <ID>"),
        ["--question-json", "1", "--operation-id", "1"]
    );
    assert_eq!(
        required_args("phux api call --request-json <JSON> <OPERATION>"),
        ["--request-json", "1", "x"]
    );
    assert_eq!(
        required_args("phux agent doc folder [FLAGS] <PATH> [--name <NAME>]"),
        ["x"]
    );
    assert!(required_args("phux terminal run <FLAGS> [ARGV]…").is_empty());
}
