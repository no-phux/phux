// What phux prints, read into plain data, and the arguments each phux command takes. No host
// service is used here, so Node runs this file as it is (`test/model.test.js`).
//
// Everything an agent wrote (a question, a suggestion, a label, a title, a folder) is untrusted:
// `clean` makes it one line of visible text before it is drawn, and none of it becomes a command
// argument except a question's id, which goes as `--id=<id>` to a process started without a shell.

const { STATES, ATTENTION, urgentFirst } = require("./priority");
const TARGET = /^(?:[A-Za-z0-9][A-Za-z0-9._-]{0,62}\/)?@[1-9][0-9]{0,8}$/;
const APPROVAL_ID = /^[0-9a-f]{32}$/;
const ASK_TITLE = /^phux-ask(?:\[|:)/;
const MAX_ID = 256;
const MAX_QUESTIONS = 64;
const MAX_CHOICES = 12;

/**
 * One line of visible text from untrusted text: control characters become spaces, bidirectional
 * overrides and invisible marks go, runs of space collapse, and it ends at `max` characters.
 * @param {unknown} value
 * @param {number} max
 * @returns {string}
 */
function clean(value, max) {
    if (typeof value !== "string") return "";
    let out = "";
    for (const ch of value) {
        const c = ch.codePointAt(0) || 0;
        const hidden =
            (c >= 0x202a && c <= 0x202e) ||
            (c >= 0x2066 && c <= 0x2069) ||
            c === 0x200b ||
            c === 0x200e ||
            c === 0x200f ||
            c === 0x061c ||
            c === 0x2060 ||
            c === 0xfeff;
        if (hidden) continue;
        out += c < 0x20 || (c >= 0x7f && c <= 0x9f) || c === 0x2028 || c === 0x2029 ? " " : ch;
    }
    const chars = Array.from(out.replace(/\s+/g, " ").trim());
    if (chars.length <= max) return chars.join("");
    return chars.slice(0, Math.max(0, max - 1)).join("") + "…";
}

/**
 * @param {unknown} text
 * @returns {Record<string, any> | null}
 */
function parse(text) {
    if (typeof text !== "string") return null;
    try {
        const value = JSON.parse(text);
        return value && typeof value === "object" && !Array.isArray(value) ? value : null;
    } catch {
        return null;
    }
}

/**
 * The error object phux writes to stderr when a `--json` command fails.
 * @param {unknown} stderr
 * @returns {{ code: string, message: string }}
 */
function failure(stderr) {
    const lines = typeof stderr === "string" ? stderr.split(/\r?\n/) : [];
    for (let i = lines.length - 1; i >= 0; i -= 1) {
        const doc = parse(lines[i]);
        if (doc && doc.error && typeof doc.error.code === "string") {
            return { code: clean(doc.error.code, 64), message: clean(doc.error.message, 300) };
        }
    }
    return { code: "", message: clean(lines.join(" "), 300) };
}

/**
 * @param {unknown} value
 * @returns {boolean}
 */
function isTarget(value) {
    return typeof value === "string" && TARGET.test(value);
}

/**
 * A phux session name this plugin will pass on: no control characters, and no leading hyphen a
 * command could read as a flag.
 * @param {unknown} value
 * @returns {boolean}
 */
function isSession(value) {
    return typeof value === "string" && value.length > 0 && value.length <= 128 && !/^-|[\0-\x1f\x7f]/.test(value);
}

/** @param {Record<string, any>} row */
function agentIdentity(row) {
    const agent = row.agent && typeof row.agent === "object" ? row.agent : {};
    const detected = clean(agent.kind, 32) || "unknown";
    const state = STATES.indexOf(row.state) >= 0 ? row.state : "unknown";
    if (detected === "unknown" && state !== "blocked") return null;
    // Display the agent id (`opencode`), not the detector enum (`open_code`).
    const kind = clean(agent.id, 32) || detected;
    return { kind, label: clean(agent.label, 48) || kind, state };
}

/** @param {Record<string, any>} row @param {string} session @returns {PhuxAgent | null} */
function agentRow(row, session) {
    const identity = agentIdentity(row);
    if (!identity) return null;
    const resource = row.agent_session && row.agent_session.resource;
    const asking = typeof row.title === "string" && ASK_TITLE.test(row.title);
    return {
        terminal: row.terminal,
        session,
        ...identity,
        attention: ATTENTION.indexOf(row.attention) >= 0 ? row.attention : "none",
        asking,
        title: asking ? "" : clean(row.title, 120),
        cwd: clean(row.cwd, 200),
        why: clean(row.explanation, 240),
        conversation: isTarget(resource) && resource !== row.terminal ? resource : "",
    };
}

/**
 * `phux agent list --json`: the panes that hold an agent, most urgent first, and every session.
 * Null when the document is not one this plugin reads.
 * @param {unknown} stdout
 * @returns {{ agents: PhuxAgent[], sessions: string[], panes: number } | null}
 */
function readAgents(stdout) {
    const doc = parse(stdout);
    if (!doc || doc.schema_version !== 1 || !Array.isArray(doc.agents)) return null;
    /** @type {PhuxAgent[]} */
    const agents = [];
    /** @type {Set<string>} */
    const sessionNames = new Set();
    let panes = 0;
    for (const row of doc.agents) {
        if (!row || !isTarget(row.terminal)) continue;
        panes += 1;
        const session = isSession(row.session) ? row.session : "";
        if (session) sessionNames.add(session);
        const agent = agentRow(row, session);
        if (agent) agents.push(agent);
    }
    agents.sort(urgentFirst);
    const sessions = Array.from(sessionNames).sort();
    return { agents, sessions, panes };
}

/**
 * The resources whose questions a poll reads: panes that say they wait on a person every time,
 * and every agent's on a `deep` poll, since an agent can ask without declaring itself blocked.
 * @param {PhuxAgent[]} agents
 * @param {boolean} deep
 * @returns {{ target: string, agent: PhuxAgent }[]}
 */
function questionTargets(agents, deep) {
    /** @type {{ target: string, agent: PhuxAgent }[]} */
    const out = [];
    for (const agent of agents) {
        if (!deep && agent.state !== "blocked" && !agent.asking) continue;
        out.push({ target: agent.terminal, agent });
        if (agent.conversation) out.push({ target: agent.conversation, agent });
    }
    return out;
}

/**
 * @param {unknown} id
 * @returns {boolean}
 */
function usableId(id) {
    return typeof id === "string" && id.length > 0 && id.length <= MAX_ID && id.indexOf("\0") < 0;
}

/**
 * A provider question's reference, kept exactly as phux gave it.
 * @param {any} ref
 * @returns {boolean}
 */
function usableReference(ref) {
    return (
        !!ref &&
        typeof ref === "object" &&
        typeof ref.authority === "string" &&
        typeof ref.conversation === "string" &&
        usableId(ref.activation) &&
        usableId(ref.id) &&
        typeof ref.revision === "string" &&
        /^[0-9a-fA-F]{64}$/.test(ref.revision)
    );
}

/**
 * @param {any} raw
 * @param {string} target
 * @param {PhuxAgent} agent
 * @returns {PhuxQuestion | null}
 */
function ptyQuestion(raw, target, agent) {
    const id = typeof raw.id === "string" ? raw.id : "";
    const suggestions = Array.isArray(raw.suggestions) ? raw.suggestions.slice(0, MAX_CHOICES) : [];
    /** @type {PhuxChoice[]} */
    const choices = suggestions.map((/** @type {unknown} */ text, /** @type {number} */ i) => ({
        label: clean(text, 60) || `Option ${i + 1}`,
        detail: "",
        optionId: "",
    }));
    const answerable = usableId(id) && choices.length > 0;
    return {
        key: `pty\n${target}\n${id}`,
        kind: "pty",
        target,
        terminal: agent.terminal,
        session: agent.session,
        agent: agent.label,
        id,
        text: clean(raw.question, 600) || "The agent is waiting for an answer.",
        choices: answerable ? choices : [],
        note: answerable ? "" : "Answer this one in its pane.",
        reference: null,
    };
}

/**
 * @param {any} raw
 * @param {string} target
 * @param {PhuxAgent} agent
 * @returns {PhuxQuestion | null}
 */
function providerQuestion(raw, target, agent) {
    const ref = raw.reference;
    const question = raw.question && typeof raw.question === "object" ? raw.question : null;
    if (!usableReference(ref) || !question) return null;
    const options = Array.isArray(question.options) ? question.options.slice(0, MAX_CHOICES) : [];
    /** @type {PhuxChoice[]} */
    const choices = [];
    for (const option of options) {
        if (!option || !usableId(option.id)) continue;
        choices.push({
            label: clean(option.label, 60) || clean(option.id, 60),
            detail: clean(option.description, 160),
            optionId: option.id,
        });
    }
    const form = Array.isArray(question.questions) && question.questions.length > 0;
    let note = "";
    if (raw.response_reserved === true) note = "An answer is already on its way.";
    else if (raw.response_supported !== true || form || choices.length === 0) note = "Answer this one in phux.";
    const title = clean(question.title, 120);
    const message = clean(question.message, 600);
    return {
        key: `provider\n${target}\n${ref.activation}\n${ref.id}\n${ref.revision}`,
        kind: "provider",
        target,
        terminal: agent.terminal,
        session: agent.session,
        agent: agent.label,
        id: ref.id,
        text: [title, message].filter((part) => part.length > 0).join(": ") || "The agent is waiting for an answer.",
        choices: note ? [] : choices,
        note,
        reference: ref,
    };
}

/**
 * @param {any} raw
 * @param {string} target
 * @param {PhuxAgent} agent
 * @returns {PhuxQuestion | null}
 */
function parseQuestion(raw, target, agent) {
    if (!raw || typeof raw !== "object") return null;
    if (raw.type === "pty_evidence") return ptyQuestion(raw, target, agent);
    if (raw.type === "provider") return providerQuestion(raw, target, agent);
    return null;
}

/**
 * `phux agent questions TARGET`: what the resource asks now.
 * @param {unknown} stdout
 * @param {string} target
 * @param {PhuxAgent} agent
 * @returns {PhuxQuestion[] | null} Only a valid empty list clears cached questions.
 */
function readQuestions(stdout, target, agent) {
    const doc = parse(stdout);
    if (!doc || doc.schema_version !== 1 || !Array.isArray(doc.questions)) return null;
    /** @type {PhuxQuestion[]} */
    const out = [];
    for (const raw of doc.questions.slice(0, MAX_QUESTIONS)) {
        const question = parseQuestion(raw, target, agent);
        if (question) out.push(question);
    }
    // Future variants may coexist with supported ones. An unreadable reply
    // must never be mistaken for a definitive "no questions".
    if (doc.questions.length && !out.length) return null;
    return out;
}

/**
 * `phux approvals --json`: the actions held for a decision.
 * @param {unknown} stdout
 * @param {number} now Milliseconds since the Unix epoch.
 * @returns {PhuxApproval[] | null}
 */
function readApprovals(stdout, now) {
    const doc = parse(stdout);
    if (!doc || doc.schema_version !== 1 || !Array.isArray(doc.approvals)) return null;
    /** @type {PhuxApproval[]} */
    const out = [];
    for (const raw of doc.approvals.slice(0, MAX_QUESTIONS)) {
        if (!raw || typeof raw.id !== "string" || !APPROVAL_ID.test(raw.id)) continue;
        const requester = raw.requester && typeof raw.requester === "object" ? raw.requester : {};
        const client = Number.isInteger(requester.client) ? `client ${requester.client}` : "a client";
        const subjects = Array.isArray(raw.subjects) ? raw.subjects.slice(0, 8) : [];
        const expires = typeof raw.expires_at_ms === "number" ? raw.expires_at_ms : 0;
        out.push({
            key: `approval\n${raw.id}`,
            id: raw.id,
            requester: client,
            action: [clean(raw.method, 48), clean(raw.signal, 24)].filter((part) => part.length > 0).join(" "),
            subjects: subjects.map((/** @type {unknown} */ subject) => clean(subject, 64)).filter(Boolean).join(", "),
            secondsLeft: Math.max(0, Math.floor((expires - now) / 1000)),
            credential: raw.credential != null,
        });
    }
    return out;
}

/**
 * What approving `approval` releases, in one line: who asks, the action, and its target. The
 * confirm step shows it, and an armed Approve holds only while it stays the same.
 * @param {PhuxApproval} approval
 * @returns {string}
 */
function approvalText(approval) {
    const action = approval.action || "an action";
    const target = approval.subjects ? ` on ${approval.subjects}` : "";
    return `${approval.requester} asks to run ${action}${target}`;
}

/**
 * @param {PhuxSettings} settings
 * @param {string[]} verb
 * @param {string[]} rest
 * @returns {string[]}
 */
function command(settings, verb, rest) {
    return verb.concat(settings.socket ? ["--socket", settings.socket] : [], rest);
}

/** @param {PhuxSettings} settings */
function listArgs(settings) {
    return command(settings, ["agent", "list"], ["--json"]);
}

/**
 * @param {PhuxSettings} settings
 * @param {string} target
 */
function questionsArgs(settings, target) {
    return command(settings, ["agent", "questions"], [target]);
}

/** @param {PhuxSettings} settings */
function approvalsArgs(settings) {
    return command(settings, ["approvals"], ["--json"]);
}

/**
 * A fresh nonzero operation id as a decimal string, from a random UUID: at most 18 digits, so
 * it fits the 64 bits phux keeps.
 * @param {string} uuid
 * @returns {string}
 */
function operationId(uuid) {
    const hex = String(uuid).replace(/[^0-9a-fA-F]/g, "").padEnd(14, "0");
    const head = parseInt(hex.slice(0, 7), 16) + 1;
    const tail = parseInt(hex.slice(7, 14), 16);
    return String(head) + String(tail).padStart(9, "0");
}

/**
 * The command that answers `question` with its `index`-th choice (0-based), or null when this
 * plugin must not answer it.
 * @param {PhuxSettings} settings
 * @param {PhuxQuestion} question
 * @param {number} index
 * @param {string} uuid
 * @returns {string[] | null}
 */
function answerArgs(settings, question, index, uuid) {
    const choice = question.choices[index];
    if (!choice || !Number.isInteger(index) || !isTarget(question.target)) return null;
    if (question.kind === "pty") {
        if (!usableId(question.id)) return null;
        return command(settings, ["agent", "answer"], [
            `--id=${question.id}`,
            `--choice=${index + 1}`,
            "--json",
            question.target,
        ]);
    }
    if (!usableReference(question.reference) || !usableId(choice.optionId)) return null;
    const request = {
        question: question.reference,
        operation_id: operationId(uuid),
        response: { option_id: choice.optionId },
    };
    return command(settings, ["agent", "respond-question"], [`--request-json=${JSON.stringify(request)}`]);
}

/**
 * @param {PhuxSettings} settings
 * @param {PhuxApproval} approval
 * @param {boolean} approve
 * @returns {string[] | null}
 */
function decisionArgs(settings, approval, approve) {
    if (!APPROVAL_ID.test(approval.id) || (approve && approval.credential)) return null;
    return approve
        ? command(settings, ["approve"], ["--yes", "--json", approval.id])
        : command(settings, ["deny"], ["--json", approval.id]);
}

/**
 * @param {PhuxSettings} settings
 * @param {string} session
 * @param {string} directory
 * @returns {string[] | null}
 */
function newArgs(settings, session, directory) {
    if (!isSession(session)) return null;
    const rest = ["--json", `--session=${session}`];
    if (directory) rest.push(`--cwd=${directory}`);
    return command(settings, ["new"], rest);
}

/**
 * @param {PhuxSettings} settings
 * @param {string} session
 * @returns {string[] | null}
 */
function attachArgs(settings, session) {
    return isSession(session) ? command(settings, ["attach"], [session]) : null;
}

/**
 * A session name from what the user typed or a folder: its last path segment, without the
 * characters phux targets give meaning to.
 * @param {string} text
 * @returns {string}
 */
function sessionName(text) {
    const last = clean(text, 400).split(/[\\/]/).filter(Boolean).pop() || "";
    return last.replace(/[^A-Za-z0-9._-]+/g, "-").replace(/^[-.]+|[-.]+$/g, "").slice(0, 48);
}

/**
 * What to tell the user after a command phux refused. `sent` says the answer may have reached
 * the agent, so the same question must not be answered again from here.
 * @param {{ code: string, message: string }} error
 * @returns {{ title: string, detail: string, sent: boolean }}
 */
function refusal(error) {
    switch (error.code) {
        case "ask_stale":
        case "no_active_ask":
            return { title: "The agent moved on", detail: "Nothing was sent.", sent: false };
        case "unlisted_answer":
        case "choice_out_of_range":
        case "no_suggestions":
            return { title: "That choice is no longer offered", detail: "Nothing was sent.", sent: false };
        case "answer_refused":
            return { title: "phux refused the answer", detail: "Nothing was sent. Try again.", sent: false };
        case "answer_delivery_unknown":
            return {
                title: "The answer may have partly arrived",
                detail: "Look at the pane before answering again.",
                sent: true,
            };
        case "no_server":
            return { title: "No phux server is running", detail: "Start one with `phux server --ensure`.", sent: false };
        default:
            return { title: "phux refused", detail: error.message || error.code || "No reason given.", sent: false };
    }
}

/**
 * Why a fleet read failed, as a status.
 * @param {{ error?: string, timedOut?: boolean, stderr?: string }} out
 * @returns {{ status: PhuxStatus, message: string }}
 */
function unavailable(out) {
    if (out.error) return { status: "missing", message: clean(out.error, 200) };
    if (out.timedOut) return { status: "error", message: "phux did not answer in time." };
    const error = failure(out.stderr);
    if (error.code === "no_server") return { status: "no_server", message: "" };
    return { status: "error", message: error.message || error.code || "phux failed." };
}

/**
 * @param {PhuxStatus} status
 * @param {string} message
 * @returns {PhuxSnapshot}
 */
function snapshot(status, message) {
    return { status, message, agents: [], sessions: [], panes: 0, questions: [], approvals: [] };
}

/**
 * @param {PhuxSnapshot} snap
 * @returns {number}
 */
function waiting(snap) {
    return snap.questions.length + snap.approvals.length;
}

/**
 * @param {unknown} executable
 * @param {unknown} socket
 * @returns {PhuxSettings}
 */
function settings(executable, socket) {
    const program = typeof executable === "string" ? executable.trim() : "";
    return {
        executable: program.length > 0 && program.indexOf("\0") < 0 ? program : "phux",
        socket: typeof socket === "string" && socket.indexOf("\0") < 0 ? socket.trim() : "",
    };
}

module.exports = {
    answerArgs,
    approvalText,
    approvalsArgs,
    attachArgs,
    clean,
    decisionArgs,
    failure,
    isSession,
    isTarget,
    listArgs,
    newArgs,
    operationId,
    questionTargets,
    questionsArgs,
    readAgents,
    readApprovals,
    readQuestions,
    refusal,
    sessionName,
    settings,
    snapshot,
    unavailable,
    waiting,
};
