// Both halves of the plugin, loaded as the host loads them, against a recorded phux.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const { create, walk, texts, buttons } = require("./host.js");

const fixture = (name) => fs.readFileSync(path.join(__dirname, "fixtures", name), "utf8");
const ok = (stdout) => ({ ok: true, stdout });
const refuse = (code) => ({
    ok: false,
    code: code === "answer_delivery_unknown" ? 3 : 2,
    stderr: JSON.stringify({ schema_version: 1, error: { code, message: "refused" }, exit_code: 2 }),
});
const noQuestions = ok(JSON.stringify({ schema_version: 1, questions: [] }));

/** A phux with the fixture fleet: `@2` asks, and `answer` replies with `answered`. */
function fleet(answered) {
    return (args) => {
        const verb = args.slice(0, 2).join(" ");
        if (verb === "agent list") return ok(fixture("agent-list.json"));
        if (verb === "agent questions") return args.includes("@2") ? ok(fixture("questions-pty.json")) : noQuestions;
        if (args[0] === "approvals") return ok(fixture("approvals.json"));
        if (verb === "agent answer") return answered;
        if (args[0] === "new") return ok(JSON.stringify({ schema_version: 1, session: "app", terminal_id: 4 }));
        if (args[0] === "approve" || args[0] === "deny") return ok("{}");
        throw new Error(`unexpected phux ${args.join(" ")}`);
    };
}

const commands = (host) => host.runs.map((run) => run.args.join(" "));
const press = async (host, label) => {
    const button = buttons(host.panel()).find((b) => b.props.text === label);
    assert.ok(button, `no ${label} button`);
    assert.notEqual(button.props.disabled, true, `${label} is disabled`);
    button.props.onPress();
    await host.settle();
};

test("the app half reads the fleet with documented commands and provides it", async () => {
    const host = await create(fleet(ok("{}"))).start();
    assert.deepEqual(commands(host), [
        "agent list --json",
        "approvals --json",
        "agent questions @2",
        "agent questions @1",
        "agent questions @3",
    ]);
    assert.ok(host.runs.every((run) => run.program === "phux" && run.timeout > 0));
    const lines = texts(host.panel());
    assert.ok(lines.includes("3 agents · 3 waiting"));
    assert.ok(lines.includes("Deploy to staging?"));
    assert.ok(lines.includes("SIGNAL_TERMINAL kill on terminal:3"));
    assert.deepEqual(host.window.added.titlebar.waiting.show().label, "3 waiting");
    assert.deepEqual(host.notifications, [], "what already waits at launch is not announced");
});

const snapshot = (host) => host.app.GetService("Contracts").Use("phux").Get().snapshot;
const agents = (count, blocked) => Array.from({ length: count }, (_, i) => ({
    terminal: `@${i + 1}`,
    agent: { kind: "claude" },
    state: i < blocked ? "blocked" : "working",
}));

function pollingHost(rows, questions) {
    return create((args) => {
        if (args[1] === "list") return ok(JSON.stringify({ schema_version: 1, agents: rows }));
        if (args[1] === "questions") return questions(args[2]);
        return ok(JSON.stringify({ schema_version: 1, approvals: [] }));
    });
}

for (const [count, blocked, polls] of [[33, 33, 2], [1000, 1000, 32], [33, 32, 6], [1000, 32, 156]]) {
    test(`bounded polls reach ${count} targets (${blocked} blocked) in ${polls} reads`, async () => {
        const seen = new Set();
        const asked = ok(fixture("questions-pty.json"));
        const host = pollingHost(agents(count, blocked), (target) => {
            seen.add(target);
            return target === "@1" || target === `@${count}` ? asked : noQuestions;
        });
        for (let i = 0; i < polls; i++) {
            host.runs.length = 0;
            if (i === 0) await host.start();
            else await host.tick();
            const batch = host.runs.filter((run) => run.args[1] === "questions");
            assert.equal(batch.length, 32);
            if (i % 5 !== 0) assert.ok(batch.every((run) => Number(run.args[2].slice(1)) <= blocked));
            if (i === 0) assert.ok(texts(host.panel()).includes(snapshot(host).message));
            assert.equal(snapshot(host).questions[0].target, "@1");
        }
        assert.equal(seen.size, count);
        assert.equal(snapshot(host).message, "");
        assert.deepEqual(snapshot(host).questions.map((q) => q.target), ["@1", `@${count}`]);
    });
}

test("partial reads retain questions until a valid empty reply or removal of the binding", async () => {
    const rows = agents(2, 2);
    rows[0].agent_session = { resource: "@3" };
    let reply = ok(fixture("questions-pty.json"));
    const host = await pollingHost(rows, () => {
        if (reply instanceof Error) throw reply;
        return reply;
    }).start();
    for (reply of [
        new Error("disconnected"), refuse("unavailable"), ok("{"),
        ok('{"schema_version":2,"questions":[]}'), ok('{"schema_version":1,"questions":[null]}'),
    ]) {
        await host.tick();
        assert.equal(snapshot(host).questions.length, 3);
        assert.match(snapshot(host).message, /3 of 3/);
    }
    rows.pop();
    delete rows[0].agent_session;
    await host.tick();
    assert.deepEqual(snapshot(host).questions.map((q) => q.target), ["@1"]);
    reply = noQuestions;
    await host.tick();
    assert.deepEqual(snapshot(host).questions, []);
    assert.equal(snapshot(host).message, "");
    assert.deepEqual(host.notifications, []);
});

test("changing sockets discards cached questions even when terminal numbers match", async () => {
    let reply = ok(fixture("questions-pty.json"));
    const host = await pollingHost(agents(33, 33), () => reply).start();
    assert.equal(snapshot(host).questions.length, 32);
    reply = refuse("unavailable");
    host.store("socket", "").Set("/other.sock");
    await host.settle();
    assert.deepEqual(snapshot(host).questions, []);
});

test("a custom program and socket reach every command", async () => {
    const host = create(fleet(ok("{}")));
    host.store("executable", "phux").Set("/opt/phux/bin/phux");
    host.store("socket", "").Set("/tmp/x.sock");
    await host.start();
    assert.ok(host.runs.every((run) => run.program === "/opt/phux/bin/phux"));
    assert.equal(commands(host)[0], "agent list --socket /tmp/x.sock --json");
});

test("a new question raises one notification, and none when notifications are off", async () => {
    let asking = false;
    const host = await create((args) => {
        if (args[1] === "questions" && args.includes("@2") && !asking) return noQuestions;
        if (args[0] === "approvals") return ok(JSON.stringify({ schema_version: 1, approvals: [] }));
        return fleet(ok("{}"))(args);
    }).start();
    assert.equal(host.window.added.titlebar.waiting.show(), null);
    asking = true;
    await host.tick();
    assert.equal(host.notifications.length, 1);
    assert.equal(host.notifications[0].body, "deployer: Deploy to staging?");
    await host.tick();
    assert.equal(host.notifications.length, 1, "the same question is announced once");

    const quiet = create(fleet(ok("{}")));
    quiet.store("notify", true).Set(false);
    await quiet.start();
    await quiet.tick();
    assert.deepEqual(quiet.notifications, []);
});

test("answering sends the choice by position and locks the question until phux drops it", async () => {
    const host = await create(fleet(ok("{}"))).start();
    await press(host, "no");
    assert.ok(commands(host).includes("agent answer --id=deploy-7 --choice=2 --json @2"));
    assert.deepEqual(host.toasts.pop(), ["success", "Answered deployer", "no"]);
    const again = buttons(host.panel()).filter((b) => b.props.text === "yes" || b.props.text === "no");
    assert.ok(again.every((b) => b.props.disabled === true));
});

test("a stale question types nothing and says the agent moved on", async () => {
    const host = await create(fleet(refuse("ask_stale"))).start();
    await press(host, "yes");
    assert.deepEqual(host.toasts.pop(), ["error", "The agent moved on", "Nothing was sent."]);
    const yes = buttons(host.panel()).find((b) => b.props.text === "yes");
    assert.notEqual(yes.props.disabled, true, "a refused answer may be given again");
});

test("an answer whose delivery is unknown is never sent twice", async () => {
    const host = await create(fleet(refuse("answer_delivery_unknown"))).start();
    await press(host, "yes");
    assert.equal(host.toasts.pop()[1], "The answer may have partly arrived");
    const sent = commands(host).filter((c) => c.startsWith("agent answer")).length;
    const yes = buttons(host.panel()).find((b) => b.props.text === "yes");
    assert.equal(yes.props.disabled, true);
    yes.props.onPress();
    await host.settle();
    assert.equal(commands(host).filter((c) => c.startsWith("agent answer")).length, sent);
});

const ID_A = "0123456789abcdef0123456789abcdef";
const ID_B = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ID_C = "cccccccccccccccccccccccccccccccc";
const held = (id, client, subject) => ({
    id,
    requester: { client },
    method: "SIGNAL_TERMINAL",
    signal: "kill",
    subjects: [subject],
    credential: null,
    expires_at_ms: 2_000_000,
});
/** The fixture fleet, with `phux approvals` listing `list`. */
const withApprovals = (list) => (args) =>
    args[0] === "approvals" ? ok(JSON.stringify({ schema_version: 1, approvals: list })) : fleet(ok("{}"))(args);
const approves = (host) => commands(host).filter((c) => c.startsWith("approve "));
const labels = (host) => buttons(host.panel()).map((b) => b.props.text);

test("held actions: deny takes one press, and no approve for a credential request", async () => {
    const host = await create(fleet(ok("{}"))).start();
    assert.equal(labels(host).filter((l) => l === "Approve").length, 1);
    assert.equal(labels(host).filter((l) => l === "Deny").length, 2);
    await press(host, "Deny");
    assert.ok(commands(host).includes(`deny --json ${ID_A}`));
});

test("held actions: one press of Approve only arms it; the confirm approves that id", async () => {
    const host = await create(fleet(ok("{}"))).start();
    await press(host, "Approve");
    assert.deepEqual(approves(host), [], "one press never runs approve");
    assert.ok(labels(host).includes("Confirm approve") && labels(host).includes("Cancel"));
    assert.ok(texts(host.panel()).some((t) => t.includes("client 4 asks to run SIGNAL_TERMINAL kill on terminal:3")));
    await press(host, "Cancel");
    assert.ok(!labels(host).includes("Confirm approve"));
    assert.deepEqual(approves(host), []);
    await press(host, "Approve");
    await press(host, "Confirm approve");
    assert.deepEqual(approves(host), [`approve --yes --json ${ID_A}`]);
});

test("held actions: an armed Approve stays on its id when the list reorders, and lapses", async () => {
    const host = await create(withApprovals([held(ID_A, 4, "terminal:3"), held(ID_B, 5, "terminal:9")])).start();
    const first = buttons(host.panel()).find((b) => b.props.text === "Approve");
    assert.match(first.props.key, new RegExp(ID_A));
    first.props.onPress();
    await host.settle();
    // Reordered between the presses: the confirm is still on A's card, and approves A.
    host.phux = withApprovals([held(ID_B, 5, "terminal:9"), held(ID_A, 4, "terminal:3")]);
    await press(host, "Refresh");
    const confirm = buttons(host.panel()).filter((b) => b.props.text === "Confirm approve");
    assert.equal(confirm.length, 1);
    assert.match(confirm[0].props.key, new RegExp(ID_A));
    await press(host, "Confirm approve");
    assert.deepEqual(approves(host), [`approve --yes --json ${ID_A}`]);

    // A gone and C in its place: nothing stays armed, so nothing can be confirmed.
    await press(host, "Approve");
    host.phux = withApprovals([held(ID_C, 4, "terminal:3")]);
    await press(host, "Refresh");
    assert.ok(!labels(host).includes("Confirm approve"));

    // Out of time: the arm lapses on its own.
    await press(host, "Approve");
    host.now += 11_000;
    assert.ok(!labels(host).includes("Confirm approve"));
    assert.deepEqual(approves(host), [`approve --yes --json ${ID_A}`]);
});

test("agent text is drawn as plain text only", async () => {
    const hostile = "[click](https://evil.example) **bold** {1} ‮<script>";
    const host = await create((args) => {
        if (args[1] === "questions" && args.includes("@2")) {
            return ok(
                JSON.stringify({
                    schema_version: 1,
                    questions: [{ type: "pty_evidence", source: "hook", id: "q", question: hostile, suggestions: [hostile] }],
                })
            );
        }
        return fleet(ok("{}"))(args);
    }).start();
    const tree = host.panel();
    const kinds = new Set(walk(tree).map((n) => n.type));
    for (const kind of ["markdown", "rich", "genUi", "browserSurface", "code"]) assert.equal(kinds.has(kind), false, kind);
    assert.ok(texts(tree).includes("[click](https://evil.example) **bold** {1} <script>"));
    assert.ok(walk(tree).every((n) => n.type !== "text" || Object.keys(n.props).every((k) => k !== "onLink")));
});

test("jump opens the session in a terminal tab once", async () => {
    const host = await create(fleet(ok("{}"))).start();
    await press(host, "Open");
    assert.equal(host.terminals.length, 1);
    assert.deepEqual(
        [host.terminals[0].spec.command, host.terminals[0].spec.args, host.terminals[0].spec.directory],
        ["phux", ["attach", "api"], "/home/me/src/app"]
    );
    assert.deepEqual(host.opened.pop(), ["session", { sessionId: "ses_1", instance: "pty_1" }]);
    host.window.added.commands.jump.run("api");
    assert.equal(host.terminals.length, 1, "the open tab is selected instead");
    host.window.added.commands.jump.run("--socket=/x");
    assert.equal(host.terminals.length, 1);
    assert.equal(host.toasts.pop()[0], "error");
});

test("jump says so when the window refuses a terminal, and leaves no tab behind", async () => {
    const host = await create(fleet(ok("{}"))).start();
    host.terminalsAvailable = false;
    host.window.added.commands.jump.run("api");
    assert.equal(host.toasts.pop()[0], "error");
    host.terminalsAvailable = true;
    // Seen in the app: on recorded data `Available` says yes and `Create` throws.
    host.terminalRefusal = "This window can't start terminals";
    host.window.added.commands.jump.run("api");
    assert.deepEqual(host.toasts.pop(), ["error", "Could not open a terminal", "Error: This window can't start terminals"]);
    assert.equal(host.terminals.length, 0);
    assert.equal(host.opened.filter((entry) => entry[0] === "session").length, 0);
});

test("new session: named after the folder, started in it, then opened", async () => {
    const host = await create(fleet(ok("{}"))).start();
    host.window.added.commands.new.run("");
    await host.settle();
    assert.ok(commands(host).includes("new --json --session=app --cwd=/home/me/src/app"));
    assert.deepEqual(host.terminals[0].spec.args, ["attach", "app"]);
    host.window.added.commands.new.run("web");
    await host.settle();
    assert.equal(commands(host).filter((c) => c.startsWith("new ")).length, 1, "an existing session is opened");
    assert.deepEqual(host.terminals[1].spec.args, ["attach", "web"]);
});

test("without a server or a program the panel says so and asks less often", async () => {
    const down = await create(() => refuse("no_server")).start();
    assert.ok(texts(down.panel()).includes("No phux server is running"));
    assert.equal(down.timers.pop().seconds, 15);
    const missing = await create(() => ({ ok: false, error: "No such file or directory" })).start();
    assert.ok(texts(missing.panel()).includes("phux was not found"));
    assert.equal(missing.timers.pop().seconds, 60);
    assert.equal(missing.runs.length, 1);
});
