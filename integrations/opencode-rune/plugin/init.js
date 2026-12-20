// The window half: one per window. It draws the fleet the app half reads (the `phux` contract),
// answers questions and decides held actions by running `phux` with `--json`, and opens a phux
// session in a terminal tab beside the conversation.

const plugin = require("@opencode/plugin");
const ui = require("@opencode/ui");
const model = require("./model");
const views = require("./view");

const TIMEOUT = 20;
// Seconds an armed Approve waits for its confirming press.
const ARM_SECONDS = 10;

module.exports = plugin.defineWindow((ctx) => {
    const Contracts = ctx.GetService("Contracts");
    const Layout = ctx.GetService("Layout");
    const Process = ctx.GetService("Process");
    const Sessions = ctx.GetService("Sessions");
    const Store = ctx.GetService("Store");
    const System = ctx.GetService("System");
    const Terminal = ctx.GetService("Terminal");
    const Toast = ctx.GetService("Toast");

    const live = Contracts.Use("phux");
    const changed = ctx.CreateSignal();
    const executable = Store.Value("executable", "phux");
    const socket = Store.Value("socket", "");
    const notify = Store.Value("notify", true);
    const executableField = ctx.CreateEditor(executable.Get());
    const socketField = ctx.CreateEditor(socket.Get());

    const loading = model.snapshot("loading", "");
    /** @type {PhuxPanelState} */
    const state = { busy: {}, sent: {}, armed: null };
    /** @type {Record<string, { pty: PtySession, session: string }>} Terminal tabs by terminal id. */
    const tabs = {};

    live.Changed.Connect(() => {
        changed.Fire();
    });

    /** @returns {PhuxApi | null} */
    function api() {
        return live.State() === "active" ? /** @type {PhuxApi | null} */ (live.Get()) : null;
    }

    /** @returns {PhuxSnapshot} */
    function snapshot() {
        const provided = api();
        return provided ? provided.snapshot : loading;
    }

    function refresh() {
        const provided = api();
        if (provided) provided.refresh();
    }

    function current() {
        return model.settings(executable.Get(), socket.Get());
    }

    /**
     * Runs one phux command for the thing with `key`, which takes no other press until it ends.
     * Resolves with the process output, or null when one already runs.
     * @param {string} key
     * @param {string[]} args
     * @returns {Promise<ProcessOutput | null>}
     */
    async function act(key, args) {
        if (state.busy[key]) return null;
        state.busy[key] = true;
        changed.Fire();
        try {
            return await Process.RunAsync({ program: current().executable, args, timeout: TIMEOUT });
        } finally {
            delete state.busy[key];
            changed.Fire();
            refresh();
        }
    }

    /**
     * @param {ProcessOutput} out
     * @returns {{ title: string, detail: string, sent: boolean }}
     */
    function explain(out) {
        if (out.error) return { title: "phux did not start", detail: model.clean(out.error, 200), sent: false };
        if (out.timedOut) {
            return { title: "phux did not answer in time", detail: "Look at the pane before trying again.", sent: true };
        }
        return model.refusal(model.failure(out.stderr));
    }

    /**
     * @param {PhuxQuestion} question
     * @param {number} index
     */
    async function answer(question, index) {
        if (state.sent[question.key]) return;
        const args = model.answerArgs(current(), question, index, System.RandomId());
        if (!args) {
            Toast.Error("phux", "This question cannot be answered from here. Open its pane.");
            return;
        }
        const out = await act(question.key, args);
        if (!out) return;
        if (out.ok) {
            // The question stays answered here until phux stops listing it.
            state.sent[question.key] = true;
            Toast.Success(`Answered ${question.agent}`, question.choices[index].label);
            return;
        }
        const why = explain(out);
        if (why.sent) state.sent[question.key] = true;
        Toast.Error(why.title, why.detail);
    }

    /**
     * Approving a held action takes two presses, as the phux app asks for Cmd+Return: the first
     * arms it, keyed to its id and to what it releases; the second, within ARM_SECONDS,
     * confirms. Deny takes one.
     * @param {PhuxApproval} approval
     */
    function arm(approval) {
        if (approval.credential) return;
        const armed = { id: approval.id, what: model.approvalText(approval), until: System.Now() + ARM_SECONDS * 1000 };
        state.armed = armed;
        task.delay(ARM_SECONDS, () => {
            if (state.armed !== armed) return;
            state.armed = null;
            changed.Fire();
        });
        changed.Fire();
    }

    function disarm() {
        if (!state.armed) return;
        state.armed = null;
        changed.Fire();
    }

    /**
     * Whether `approval` is the armed one: the same id, releasing the same thing, in time.
     * @param {PhuxApproval} approval
     * @returns {boolean}
     */
    function armedFor(approval) {
        const armed = state.armed;
        return (
            armed != null &&
            armed.id === approval.id &&
            armed.what === model.approvalText(approval) &&
            System.Now() < armed.until
        );
    }

    /**
     * @param {PhuxApproval} approval
     * @param {boolean} approve
     */
    async function decide(approval, approve) {
        if (approve && !armedFor(approval)) {
            // Only a confirming press approves; anything else starts over.
            disarm();
            return;
        }
        if (state.armed && state.armed.id === approval.id) state.armed = null;
        const args = model.decisionArgs(current(), approval, approve);
        if (!args) {
            Toast.Error("phux", "This action needs review in a terminal: run `phux approvals`.");
            return;
        }
        const out = await act(approval.key, args);
        if (!out) return;
        if (out.ok) {
            Toast.Success(approve ? "Approved" : "Denied", approval.action);
            return;
        }
        const why = explain(out);
        Toast.Error(why.title, why.detail);
    }

    /**
     * Opens phux session `name` in a terminal tab of the routed session, or selects the tab
     * that already shows it.
     * @param {string} name
     */
    function jump(name) {
        const routed = Sessions.Routed();
        const settings = current();
        const args = model.attachArgs(settings, name);
        if (!args) {
            Toast.Error("phux", "That pane has no session to open.");
            return;
        }
        if (!routed || !Terminal.Available()) {
            Toast.Error("phux", "Open a session in a window that can start terminals first.");
            return;
        }
        for (const id of Object.keys(tabs)) {
            if (tabs[id].session === name && tabs[id].pty.Running()) {
                Layout.OpenPanel("session", { sessionId: routed.id, instance: id });
                return;
            }
        }
        /** @type {PtySession} */
        let pty;
        try {
            pty = Terminal.Create({
                directory: routed.directory,
                title: `phux ${name}`,
                command: settings.executable,
                args,
            });
        } catch (err) {
            // `Available` can say yes where `Create` still refuses (a window on recorded data).
            Toast.Error("Could not open a terminal", model.clean(String(err), 200));
            return;
        }
        // No `pty.Exited` here: the contract lists it, but the app's PtySession has no signals
        // (checked in the built app, contract 1.15). `Running()` is what the tab check reads.
        tabs[pty.Id] = { pty, session: name };
        Layout.OpenPanel("session", { sessionId: routed.id, instance: pty.Id });
    }

    /**
     * Starts a phux session named `text` (or after the routed session's folder) and opens it.
     * A session that already has that name is opened instead.
     * @param {string} text
     */
    async function create(text) {
        const routed = Sessions.Routed();
        const directory = routed ? routed.directory : "";
        const name = model.sessionName(text || directory);
        const args = model.newArgs(current(), name, directory);
        if (!args) {
            Toast.Error("phux", "Give the session a name: /phux-new NAME");
            return;
        }
        if (snapshot().sessions.indexOf(name) >= 0) {
            jump(name);
            return;
        }
        const out = await act(`new\n${name}`, args);
        if (!out) return;
        if (!out.ok) {
            const why = explain(out);
            Toast.Error(why.title, why.detail);
            return;
        }
        jump(name);
    }

    /** @type {PhuxPanelActions} */
    const actions = {
        answer: (question, index) => {
            task.spawn(answer, question, index);
        },
        decide: (approval, approve) => {
            task.spawn(decide, approval, approve);
        },
        arm,
        cancel: disarm,
        jump,
        create: (text) => {
            task.spawn(create, text);
        },
        refresh,
    };

    ctx.AddPanel({
        id: "fleet",
        title: "phux",
        description: "Agents in phux, and what waits on you",
        icon: "terminal",
        tabTitle: () => {
            const count = model.waiting(snapshot());
            return count > 0 ? `phux (${count})` : "phux";
        },
        render: (view) => {
            const snap = snapshot();
            // Answers sent from here are forgotten once phux stops listing their question.
            for (const key of Object.keys(state.sent)) {
                if (!snap.questions.some((question) => question.key === key)) delete state.sent[key];
            }
            // An armed Approve lapses when its approval is gone, changed, or out of time.
            if (state.armed && !snap.approvals.some(armedFor)) state.armed = null;
            const armed = state.armed ? state.armed.id : "";
            return view.Memo("fleet", `${live.Generation()}:${changed.Version()}:${armed}`, () =>
                views.fleet(ui, snap, state, actions)
            );
        },
    });

    ctx.AddPanel({
        id: "session",
        title: "phux session",
        icon: "terminal",
        launcher: false,
        transient: true,
        list: (_sessionId, open) =>
            open.map((id) => ({ instance: id, title: tabs[id] ? `phux ${tabs[id].session}` : "phux" })),
        render: (_view, props) => {
            const id = props.instance || "";
            const tab = tabs[id];
            const pty = tab ? tab.pty : Terminal.Attach(id);
            if (!pty) {
                return ui.col({ w: "full", h: "full", center: true }, [
                    ui.text("This phux session's terminal has ended.", { color: "text-weak" }),
                ]);
            }
            if (!tab) tabs[id] = { pty, session: pty.Title().replace(/^phux /, "") };
            return ui.terminalSurface({
                key: `phux-pty-${pty.Id}`,
                session: pty,
                w: "full",
                h: "full",
                width: props.width,
                height: props.height,
                focused: props.active,
            });
        },
        onClose: (props) => {
            const tab = tabs[props.instance || ""];
            if (!tab) return;
            // Closing the tab detaches this client; the phux session keeps running.
            tab.pty.Close();
            delete tabs[props.instance || ""];
        },
    });

    ctx.AddTitlebarItem({
        id: "waiting",
        show: () => {
            const count = model.waiting(snapshot());
            if (count === 0) return null;
            return { label: `${count} waiting`, title: `phux: ${count} waiting on you`, icon: "terminal" };
        },
        run: () => {
            Layout.OpenPanel("fleet");
        },
    });

    ctx.AddCommand({
        id: "open",
        title: "phux: Toggle fleet panel",
        description: "Agents in phux, and what waits on you",
        keywords: "phux agents fleet terminal multiplexer",
        slash: { name: "phux" },
        requiresSession: true,
        run: () => {
            Layout.TogglePanel("fleet");
        },
    });

    ctx.AddCommand({
        id: "refresh",
        title: "phux: Refresh",
        keywords: "phux agents reload",
        run: refresh,
    });

    ctx.AddCommand({
        id: "jump",
        title: "phux: Jump to a session",
        description: "The session you name, or the one of the first agent waiting on you",
        keywords: "phux attach session agent waiting",
        slash: { name: "phux-jump", arguments: true },
        requiresSession: true,
        run: (input) => {
            const snap = snapshot();
            const typed = model.clean(input || "", 128);
            const first = snap.questions.find((question) => question.session) || snap.agents.find((agent) => agent.session);
            const name = typed || (first ? first.session : "");
            if (!name) {
                Toast.Info("phux", "No agent is waiting. Name a session: /phux-jump NAME");
                return;
            }
            jump(name);
        },
    });

    ctx.AddCommand({
        id: "new",
        title: "phux: New session here",
        description: "A phux session in this session's folder, opened in a terminal tab",
        keywords: "phux new session start",
        slash: { name: "phux-new", arguments: true },
        requiresSession: true,
        run: (input) => {
            task.spawn(create, input || "");
        },
    });

    /**
     * Saves a field's text to its store when the user presses Enter or leaves the field.
     * @param {Editor} editor
     * @param {StoreValue<string>} store
     */
    function commit(editor, store) {
        const save = () => {
            store.Set(editor.Text().trim());
        };
        editor.Submitted.Connect(save);
        editor.FocusChanged.Connect((focused) => {
            if (!focused) save();
        });
    }
    commit(executableField, executable);
    commit(socketField, socket);

    ctx.AddSetting({
        id: "phux-executable",
        title: "phux program",
        description: "The phux command, as a name on PATH or a full path",
        keywords: "phux path binary executable",
        render: () => ui.field({ editor: executableField, placeholder: "phux", size: "small", w: 240 }),
    });

    ctx.AddSetting({
        id: "phux-socket",
        title: "phux server socket",
        description: "Leave empty for your own server",
        keywords: "phux socket server",
        render: () => ui.field({ editor: socketField, placeholder: "Default", size: "small", w: 240 }),
    });

    ctx.AddSetting({
        id: "phux-notify",
        title: "Notify when an agent starts waiting",
        description: "A system notification for each new question or held action",
        keywords: "phux notification question approval",
        render: () =>
            ui.switch({
                checked: notify.Get() === true,
                onChange: (event) => {
                    notify.Set(event.checked === true);
                },
            }),
    });

    ctx.Disposing.Connect((reason) => {
        // A reload keeps the terminals: the panel reattaches to them by id.
        if (reason === "reload") return;
        for (const id of Object.keys(tabs)) tabs[id].pty.Close();
    });
});
