const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const model = require("../plugin/model.js");

const fixture = (name) => fs.readFileSync(path.join(__dirname, "fixtures", name), "utf8");
const settings = model.settings("phux", "");
const agent = (over) => ({ terminal: "@2", session: "api", label: "deployer", ...over });

test("agent list: agents only, most urgent first, with every session", () => {
    const fleet = model.readAgents(fixture("agent-list.json"));
    assert.deepEqual(
        fleet.agents.map((a) => [a.terminal, a.label, a.kind, a.state, a.attention]),
        [
            ["@2", "deployer", "codex", "blocked", "high"],
            ["@1", "reviewer", "claude", "working", "normal"],
            ["@3", "builder", "opencode", "idle", "none"],
        ]
    );
    // The id phux's human `agent list` prints, not the `open_code` kind enum.
    assert.equal(model.readAgents(JSON.stringify({ schema_version: 1, agents: [
        { terminal: "@1", session: "s", agent: { kind: "open_code" }, state: "idle" },
    ] })).agents[0].kind, "open_code", "without an id the kind is shown as phux gives it");
    assert.deepEqual(fleet.sessions, ["api", "demo", "web"]);
    assert.equal(fleet.panes, 3);
});

test("agent list: rows this plugin cannot address are dropped, plain shells are not agents", () => {
    const doc = {
        schema_version: 1,
        agents: [
            { terminal: "@7; rm -rf /", session: "x", agent: { kind: "claude" }, state: "working" },
            { terminal: "@4", session: "x", agent: { kind: "unknown" }, state: "unknown" },
            { terminal: "mini/@7", session: "-bad", agent: { kind: "pi", label: "far" }, state: "weird" },
        ],
    };
    const fleet = model.readAgents(JSON.stringify(doc));
    assert.deepEqual(
        fleet.agents.map((a) => [a.terminal, a.session, a.state]),
        [["mini/@7", "", "unknown"]]
    );
    assert.equal(fleet.panes, 2);
    assert.equal(model.readAgents("not json"), null);
    assert.equal(model.readAgents(JSON.stringify({ schema_version: 2, agents: [] })), null);
});

test("agent list: large shell inventories yield sorted unique sessions without growing array scans", () => {
    const names = Array.from({ length: 4096 }, (_, i) => `session-${4096 - i}`);
    names.push("__proto__", "constructor", "10", "2");
    const agents = names.concat(names).map((session, i) => ({ terminal: `@${i + 1}`, session }));
    agents.push({ terminal: "@9999", session: "-invalid" }, { terminal: "bad", session: "ignored" });
    const input = JSON.stringify({ schema_version: 1, agents });

    // Catch a per-pane indexOf on the growing session list without a wall-clock threshold.
    const indexOf = Array.prototype.indexOf;
    let fleet;
    try {
        Array.prototype.indexOf = function (...args) {
            if (this.length > 64) assert.fail("linear search on a large array");
            return indexOf.apply(this, args);
        };
        fleet = model.readAgents(input);
    } finally {
        Array.prototype.indexOf = indexOf;
    }
    assert.deepEqual(fleet, { agents: [], sessions: names.sort(), panes: agents.length - 1 });
});

test("clean: one line of visible text, bounded", () => {
    assert.equal(model.clean("a\u001b[31mb\r\nc\u0000d", 40), "a [31mb c d");
    assert.equal(model.clean("safe‮gnp.exe⁦", 40), "safegnp.exe");
    assert.equal(model.clean("x".repeat(50), 10), "xxxxxxxxx…");
    assert.equal(model.clean({ toString: () => "no" }, 10), "");
});

test("a pane question is answered by position, with its id as one argument", () => {
    const [question] = model.readQuestions(fixture("questions.json"), "@2", agent());
    assert.equal(question.text, "Deploy to staging?");
    assert.deepEqual(
        question.choices,
        ["yes", "no"]
    );
    assert.deepEqual(model.answerArgs(settings, question, 1), [
        "agent",
        "answer",
        "--id=deploy-7",
        "--revision=1",
        "--choice=2",
        "--json",
        "@2",
    ]);
    assert.deepEqual(model.answerArgs(model.settings("phux", "/tmp/s.sock"), question, 0).slice(0, 4), [
        "agent",
        "answer",
        "--socket",
        "/tmp/s.sock",
    ]);
    assert.equal(model.answerArgs(settings, question, 2), null);
});

test("a hostile question id cannot become a flag, and an unusable one is not answerable", () => {
    const doc = (id) =>
        JSON.stringify({
            schema_version: 1,
            questions: [{ id, revision: 1, question: "ok?", suggestions: ["y"] }],
        });
    const [flag] = model.readQuestions(doc("--socket=/tmp/evil"), "@2", agent());
    assert.equal(model.answerArgs(settings, flag, 0)[2], "--id=--socket=/tmp/evil");
    for (const id of ["", "a\u0000b", "x".repeat(300)]) {
        const [question] = model.readQuestions(doc(id), "@2", agent());
        assert.deepEqual(question.choices, []);
        assert.equal(question.note, "Answer this one in its pane.");
        assert.equal(model.answerArgs(settings, question, 0), null);
    }
});

test("the longer words of a question are shown, and a changed one is another question", () => {
    const read = (question) => model.readQuestions(JSON.stringify({ schema_version: 1, questions: [question] }), "@9", agent())[0];
    const asked = { id: "perm-1", revision: 1, question: "Run a command", body: "rm -rf build", suggestions: ["Allow", "Deny"] };
    assert.equal(read(asked).text, "Run a command: rm -rf build");
    assert.equal(read(asked).key, read({ ...asked, body: null }).key);
    assert.notEqual(read(asked).key, read({ ...asked, revision: 2 }).key);
    // The answer goes to the one that was shown.
    assert.ok(model.answerArgs(settings, read({ ...asked, revision: 2 }), 0).includes("--revision=2"));
});

test("approvals: credential requests cannot be approved from here", () => {
    const approvals = model.readApprovals(fixture("approvals.json"), 1_000_000);
    assert.deepEqual(
        approvals.map((a) => [a.id.slice(0, 4), a.requester, a.action, a.subjects, a.secondsLeft, a.credential]),
        [
            ["0123", "client 4", "SIGNAL_TERMINAL kill", "terminal:3", 121, false],
            ["aaaa", "client 3", "CREDENTIAL_REQUEST", "", 20, true],
        ]
    );
    assert.deepEqual(model.decisionArgs(settings, approvals[0], true), [
        "approve",
        "--yes",
        "--json",
        "0123456789abcdef0123456789abcdef",
    ]);
    assert.deepEqual(model.decisionArgs(settings, approvals[0], false), [
        "deny",
        "--json",
        "0123456789abcdef0123456789abcdef",
    ]);
    assert.equal(model.decisionArgs(settings, approvals[1], true), null);
    assert.ok(model.decisionArgs(settings, approvals[1], false));
    assert.equal(model.decisionArgs(settings, { ...approvals[0], id: "--yes" }, false), null);
});

test("refusals: only an unknown outcome marks the answer as possibly sent", () => {
    const stale = model.failure(fixture("answer-stale.stderr.json"));
    assert.equal(stale.code, "no_active_ask");
    assert.deepEqual(model.refusal(stale), { title: "The agent moved on", detail: "Nothing was sent.", sent: false });
    for (const code of ["outcome_unknown", "server_disconnected", "timeout"]) {
        assert.equal(model.refusal({ code, message: "" }).sent, true, code);
    }
    assert.equal(model.refusal({ code: "answer_refused", message: "" }).sent, false);
    assert.equal(model.refusal({ code: "new_code", message: "why" }).detail, "why");
    assert.equal(model.failure("plain text\n").code, "");
});

test("a failed read says whether phux is missing, has no server, or broke", () => {
    assert.equal(model.unavailable({ error: "No such file" }).status, "missing");
    assert.equal(
        model.unavailable({ stderr: '{"schema_version":1,"error":{"code":"no_server","message":"x"},"exit_code":1}' }).status,
        "no_server"
    );
    assert.equal(model.unavailable({ timedOut: true }).status, "error");
    assert.equal(model.unavailable({ stderr: "boom" }).message, "boom");
});

test("sessions: names become arguments only when they cannot be flags", () => {
    assert.deepEqual(model.attachArgs(settings, "api"), ["attach", "api"]);
    assert.equal(model.attachArgs(settings, "--socket=/x"), null);
    assert.equal(model.attachArgs(settings, "a\nb"), null);
    assert.equal(model.sessionName("/home/me/src/My App!"), "My-App");
    assert.equal(model.sessionName("--force"), "force");
    assert.deepEqual(model.newArgs(settings, "app", "/home/me/src/app"), [
        "new",
        "--json",
        "--session=app",
        "--cwd=/home/me/src/app",
    ]);
    assert.equal(model.newArgs(settings, "", "/x"), null);
});

test("questions are read for waiting panes, and for every agent on a deep read", () => {
    const fleet = model.readAgents(fixture("agent-list.json"));
    assert.deepEqual(
        model.questionTargets(fleet.agents, false).map((t) => t.target),
        ["@2"]
    );
    assert.deepEqual(
        model.questionTargets(fleet.agents, true).map((t) => t.target),
        ["@2", "@1", "@3"]
    );
    const session = [{ ...fleet.agents[0], conversation: "@9" }];
    assert.deepEqual(
        model.questionTargets(session, false).map((t) => t.target),
        ["@2", "@9"]
    );
});
