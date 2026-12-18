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
    const [question] = model.readQuestions(fixture("questions-pty.json"), "@2", agent());
    assert.equal(question.text, "Deploy to staging?");
    assert.deepEqual(
        question.choices.map((c) => c.label),
        ["yes", "no"]
    );
    assert.deepEqual(model.answerArgs(settings, question, 1, "u"), [
        "agent",
        "answer",
        "--id=deploy-7",
        "--choice=2",
        "--json",
        "@2",
    ]);
    assert.deepEqual(model.answerArgs(model.settings("phux", "/tmp/s.sock"), question, 0, "u").slice(0, 4), [
        "agent",
        "answer",
        "--socket",
        "/tmp/s.sock",
    ]);
    assert.equal(model.answerArgs(settings, question, 2, "u"), null);
});

test("a hostile question id cannot become a flag, and an unusable one is not answerable", () => {
    const doc = (id) =>
        JSON.stringify({
            schema_version: 1,
            questions: [{ type: "pty_evidence", source: "sentinel", id, question: "ok?", suggestions: ["y"] }],
        });
    const [flag] = model.readQuestions(doc("--socket=/tmp/evil"), "@2", agent());
    assert.equal(model.answerArgs(settings, flag, 0, "u")[2], "--id=--socket=/tmp/evil");
    for (const id of ["", "a\u0000b", "x".repeat(300)]) {
        const [question] = model.readQuestions(doc(id), "@2", agent());
        assert.deepEqual(question.choices, []);
        assert.equal(question.note, "Answer this one in its pane.");
        assert.equal(model.answerArgs(settings, question, 0, "u"), null);
    }
});

test("a provider question answers with its exact reference and a fresh operation id", () => {
    const questions = model.readQuestions(fixture("questions-provider.json"), "@9", agent());
    assert.equal(questions.length, 2);
    const [permission, form] = questions;
    assert.equal(permission.text, "Run a command: rm -rf build");
    assert.deepEqual(
        permission.choices.map((c) => [c.label, c.optionId]),
        [
            ["Allow once", "allow-once"],
            ["Deny", "deny-once"],
        ]
    );
    const args = model.answerArgs(settings, permission, 1, "3f2b8c1e-9a4d-4e6f-8b7a-0c1d2e3f4a5b");
    assert.deepEqual(args.slice(0, 2), ["agent", "respond-question"]);
    const request = JSON.parse(args[2].replace(/^--request-json=/, ""));
    assert.deepEqual(request.question, JSON.parse(fixture("questions-provider.json")).questions[0].reference);
    assert.deepEqual(request.response, { option_id: "deny-once" });
    assert.match(request.operation_id, /^[1-9][0-9]{0,17}$/);
    assert.deepEqual(form.choices, []);
    assert.equal(form.note, "Answer this one in phux.");
});

test("operation ids are nonzero decimal strings that fit 64 bits", () => {
    for (const uuid of ["00000000-0000-0000-0000-000000000000", "ffffffff-ffff-ffff-ffff-ffffffffffff", ""]) {
        const id = model.operationId(uuid);
        assert.match(id, /^[1-9][0-9]{0,17}$/);
        assert.ok(BigInt(id) > 0n && BigInt(id) < 2n ** 64n);
    }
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

test("refusals: only an unknown delivery marks the answer as possibly sent", () => {
    const stale = model.failure(fixture("answer-stale.stderr.json"));
    assert.equal(stale.code, "ask_stale");
    assert.deepEqual(model.refusal(stale), { title: "The agent moved on", detail: "Nothing was sent.", sent: false });
    assert.equal(model.refusal({ code: "answer_delivery_unknown", message: "" }).sent, true);
    assert.equal(model.refusal({ code: "choice_out_of_range", message: "" }).sent, false);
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
