// The fleet panel's tree, from a snapshot. Every string an agent wrote arrives here already
// cleaned by `model.js`, and is drawn with `ui.text` only: never as Markdown, a link or a format.

const model = require("./model");

const TITLE = Object.freeze({ size: 13, weight: "semibold", color: "text-strong", truncate: true });
const HEADING = Object.freeze({ size: 11, weight: "medium", color: "text-weaker", tracking: 0.4 });
const BODY = Object.freeze({ size: 13, color: "text-base", wrap: true, maxLines: 8, selectable: true });
const QUIET = Object.freeze({ size: 12, color: "text-weak", truncate: true });
const NOTE = Object.freeze({ size: 12, color: "text-weak", wrap: true });
const CARD = Object.freeze({ w: "full", pad: 12, gap: 8, radius: 8, fill: "surface-1", border: "border-weak" });
const ROW = Object.freeze({ w: "full", px: 8, py: 6, gap: 8, radius: 6, align: "center", hover: "surface-hover" });

const STATE_COLOR = Object.freeze({
    blocked: "status-warning",
    working: "status-info",
    done: "status-success",
    idle: "icon-weaker",
    unknown: "icon-weaker",
});

const STATUS_TEXT = Object.freeze({
    loading: ["Reading phux…", ""],
    no_server: ["No phux server is running", "Start one with `phux server --ensure`, then refresh."],
    missing: ["phux was not found", "Install it from phux.sh, or set its path in Settings › Plugins."],
    error: ["phux could not be read", ""],
});

/**
 * @param {UiNode | null} node
 * @returns {node is UiNode}
 */
function shown(node) {
    return node != null;
}

/**
 * `props` with a tooltip, when there is one to show.
 * @param {Record<string, any>} props
 * @param {string} help
 * @returns {Record<string, any>}
 */
function hinted(props, help) {
    if (help) props.help = help;
    return props;
}

/**
 * @param {PhuxSnapshot} snap
 * @returns {string}
 */
function summary(snap) {
    if (snap.status !== "ok") return "";
    const agents = snap.agents.length === 1 ? "1 agent" : `${snap.agents.length} agents`;
    const count = model.waiting(snap);
    return count > 0 ? `${agents} · ${count} waiting` : agents;
}

/**
 * @param {any} ui
 * @param {PhuxQuestion} question
 * @param {PhuxPanelState} state
 * @param {PhuxPanelActions} on
 * @returns {UiNode}
 */
function questionCard(ui, question, state, on) {
    const busy = state.busy[question.key] === true;
    const sent = state.sent[question.key] === true;
    /** @type {UiNode[]} */
    const actions = question.choices.map((choice, index) =>
        ui.button(
            hinted(
                {
                    key: `${question.key}\n${index}`,
                    text: choice.label,
                    size: "small",
                    variant: index === 0 ? "primary" : "neutral",
                    disabled: busy || sent,
                    onPress: () => on.answer(question, index),
                },
                choice.detail
            )
        )
    );
    actions.push(
        ui.button({
            key: `${question.key}\nopen`,
            text: "Open",
            size: "small",
            variant: "ghost",
            disabled: !question.session,
            onPress: () => on.jump(question.session),
        })
    );
    let note = question.note;
    if (sent) note = "Sent. Look at the pane before answering again.";
    return ui.col(CARD, { key: question.key, role: "group", label: `Question from ${question.agent}` }, [
        ui.row({ key: "who", gap: 6, align: "center" }, [
            ui.text(question.agent, TITLE),
            ui.badge({ text: question.terminal }),
        ]),
        ui.text(question.text, BODY, { key: "text" }),
        note ? ui.text(note, NOTE, { key: "note" }) : null,
        ui.row({ key: "actions", gap: 6, wrap: true }, actions),
    ].filter(shown));
}

/**
 * @param {any} ui
 * @param {PhuxApproval} approval
 * @param {PhuxPanelState} state
 * @param {PhuxPanelActions} on
 * @returns {UiNode}
 */
function approvalCard(ui, approval, state, on) {
    const busy = state.busy[approval.key] === true;
    const what = approval.subjects ? `${approval.action} on ${approval.subjects}` : approval.action;
    // Keyed to the id, so a reordered list cannot move the confirm onto another approval.
    const armed = state.armed != null && state.armed.id === approval.id;
    /** @type {UiNode[]} */
    const actions = [];
    if (armed) {
        actions.push(
            ui.button({
                key: `${approval.key}\nconfirm`,
                text: "Confirm approve",
                size: "small",
                variant: "primary",
                disabled: busy,
                onPress: () => on.decide(approval, true),
            }),
            ui.button({
                key: `${approval.key}\ncancel`,
                text: "Cancel",
                size: "small",
                variant: "neutral",
                disabled: busy,
                onPress: () => on.cancel(),
            })
        );
    } else if (!approval.credential) {
        actions.push(
            ui.button({
                key: `${approval.key}\napprove`,
                text: "Approve",
                size: "small",
                variant: "neutral",
                disabled: busy,
                onPress: () => on.arm(approval),
            })
        );
    }
    actions.push(
        ui.button({
            key: `${approval.key}\ndeny`,
            text: "Deny",
            size: "small",
            variant: "neutral",
            disabled: busy,
            onPress: () => on.decide(approval, false),
        })
    );
    return ui.col(CARD, { key: approval.key, role: "group", label: `Held action from ${approval.requester}` }, [
        ui.row({ key: "who", gap: 6, align: "center" }, [
            ui.text("Held action", TITLE),
            ui.badge({ text: approval.requester }),
            ui.spacer(),
            ui.text(`expires in ${approval.secondsLeft}s`, QUIET),
        ]),
        ui.text(what || "An action waits for your decision.", BODY, { key: "text" }),
        armed
            ? ui.text(`Approve? ${model.approvalText(approval)}. phux runs it once, as the requester.`, NOTE, {
                  key: "confirm",
              })
            : null,
        approval.credential
            ? ui.text(`A credential request: review it in a terminal with \`phux approve ${approval.id}\`.`, NOTE, {
                  key: "note",
              })
            : null,
        ui.row({ key: "actions", gap: 6, wrap: true }, actions),
    ].filter(shown));
}

/**
 * @param {any} ui
 * @param {PhuxAgent} agent
 * @param {PhuxPanelActions} on
 * @returns {UiNode}
 */
function agentRow(ui, agent, on) {
    const place = [agent.session, agent.terminal, agent.cwd.split("/").filter(Boolean).pop() || ""]
        .filter((part) => part.length > 0)
        .join(" · ");
    return ui.row(
        ROW,
        hinted(
            {
                key: `agent\n${agent.terminal}`,
                role: "button",
                label: `${agent.label}, ${agent.state}. Open ${agent.session || agent.terminal}`,
                focusable: true,
                disabled: !agent.session,
                onPress: () => on.jump(agent.session),
            },
            agent.why
        ),
        [
            ui.box({ w: 8, h: 8, radius: 4, fill: STATE_COLOR[agent.state] }),
            ui.col({ grow: 1, minW: 0, gap: 2 }, [
                ui.row(
                    { gap: 6, align: "center" },
                    [ui.text(agent.label, TITLE), agent.kind !== agent.label ? ui.badge({ text: agent.kind }) : null].filter(
                        shown
                    )
                ),
                ui.text(agent.title || place, QUIET),
            ]),
            ui.text(agent.state, { size: 12, color: agent.state === "blocked" ? "status-warning" : "text-weak" }),
        ]
    );
}

/**
 * @param {any} ui
 * @param {string} text
 * @returns {UiNode}
 */
function heading(ui, text) {
    return ui.text(text.toUpperCase(), HEADING, { key: `heading\n${text}` });
}

/**
 * Coverage and pending decisions.
 * @param {any} ui
 * @param {PhuxSnapshot} snap
 * @param {PhuxPanelState} state
 * @param {PhuxPanelActions} on
 * @returns {UiNode[]}
 */
function waitingRows(ui, snap, state, on) {
    /** @type {UiNode[]} */
    const rows = [];
    if (snap.message) rows.push(ui.text(snap.message, NOTE, { key: "coverage" }));
    if (model.waiting(snap) > 0) {
        rows.push(heading(ui, "Waiting on you"));
        for (const question of snap.questions) rows.push(questionCard(ui, question, state, on));
        for (const approval of snap.approvals) rows.push(approvalCard(ui, approval, state, on));
    }
    return rows;
}

/**
 * @param {any} ui
 * @param {PhuxSnapshot} snap
 * @param {PhuxPanelState} state
 * @param {PhuxPanelActions} on
 * @returns {UiNode}
 */
function fleet(ui, snap, state, on) {
    /** @type {UiNode[]} */
    const body = [];
    if (snap.status !== "ok") {
        const words = STATUS_TEXT[snap.status] || STATUS_TEXT.error;
        body.push(
            ui.col({ key: "status", w: "full", py: 24, gap: 6, align: "center" }, [
                ui.text(words[0], TITLE),
                ui.text(snap.message || words[1], NOTE, { textAlign: "center" }),
            ])
        );
    } else {
        for (const row of waitingRows(ui, snap, state, on)) body.push(row);
        body.push(heading(ui, "Agents"));
        if (snap.agents.length === 0) {
            const panes = snap.panes === 1 ? "1 pane" : `${snap.panes} panes`;
            body.push(ui.text(`No agents in ${panes}. Start one in a phux session.`, NOTE, { key: "empty" }));
        }
        for (const agent of snap.agents) body.push(agentRow(ui, agent, on));
    }
    return ui.col({ w: "full", h: "full", fill: "bg-base" }, [
        ui.row({ w: "full", h: 40, px: 12, gap: 8, align: "center" }, [
            ui.text("phux", TITLE),
            ui.text(summary(snap), QUIET),
            ui.spacer(),
            ui.button({ key: "new", text: "New session", size: "small", variant: "ghost", onPress: () => on.create("") }),
            ui.button({ key: "refresh", text: "Refresh", size: "small", variant: "ghost", onPress: () => on.refresh() }),
        ]),
        ui.divider(),
        ui.col({ w: "full", grow: 1, minH: 0, pad: 12, gap: 8, scrollY: true }, body),
    ]);
}

module.exports = { fleet, summary };
