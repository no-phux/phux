// The app half: once per process, whatever the number of windows. It reads the phux fleet by
// running `phux` with `--json`, as docs/building.md prescribes for a fleet (one `agent list`, then
// the questions of the panes that wait), and provides the result to every window as the `phux`
// contract. It also raises one system notification when something new starts waiting.

const plugin = require("@opencode/plugin");
const model = require("./model");

// Seconds between reads, by what the last one found.
const INTERVAL = { loading: 4, ok: 4, no_server: 15, error: 15, missing: 60 };
// Every DEEP_EVERY-th read makes all panes eligible for the bounded question batch.
const DEEP_EVERY = 5;
const MAX_TARGETS = 32;
const TIMEOUT = 10;

module.exports = plugin.defineApp((ctx) => {
    const Process = ctx.GetService("Process");
    const Store = ctx.GetService("Store");
    const Contracts = ctx.GetService("Contracts");
    const Console = ctx.GetService("Console");
    const Notifications = ctx.GetService("Notifications");
    const System = ctx.GetService("System");

    const executable = Store.Value("executable", "phux");
    const socket = Store.Value("socket", "");
    const notify = Store.Value("notify", true);

    let snapshot = model.snapshot("loading", "");
    let published = "";
    /** @type {Record<string, boolean> | null} Null until the first read: what waits at launch is not news. */
    let known = null;
    /** @type {Record<string, { terminal: string, attempted: number, failed: boolean, questions: PhuxQuestion[] }>} */
    let cache = {};
    let source = "";
    let batch = 0;
    let reads = 0;
    let reading = false;
    let again = false;
    /** @type {TaskHandle | null} */
    let timer = null;
    let stopped = false;

    function publish() {
        const text = JSON.stringify(snapshot);
        if (text === published) return;
        published = text;
        Contracts.Provide("phux", {
            snapshot,
            refresh: () => {
                refresh();
            },
        });
    }

    /**
     * @param {PhuxSettings} settings
     * @param {string[]} args
     * @returns {Promise<ProcessOutput>}
     */
    function run(settings, args) {
        return Process.RunAsync({ program: settings.executable, args, timeout: TIMEOUT });
    }

    /** @param {PhuxSettings} settings @param {string} target */
    async function pollQuestions(settings, target) {
        try {
            return await run(settings, model.questionsArgs(settings, target));
        } catch (err) {
            Console.Warn(`[phux] reading questions for ${target} failed: ${err}`);
            return null;
        }
    }

    /** @param {PhuxAgent[]} agents @param {boolean} deep */
    function questionBatch(agents, deep) {
        // Rebuild from live bindings even on shallow reads: a conversation can leave a live pane.
        /** @type {typeof cache} */
        const next = {};
        for (const { target, agent } of model.questionTargets(agents, true)) {
            if (next[target]) continue;
            const old = cache[target];
            next[target] = old && old.terminal === agent.terminal
                ? old
                : { terminal: agent.terminal, attempted: 0, failed: false, questions: [] };
        }
        cache = next;
        // Share progress across timer and manual reads. A failing target also takes its turn.
        const eligible = model.questionTargets(agents, deep).filter(
            (entry) => cache[entry.target].terminal === entry.agent.terminal
        );
        if (eligible.length > MAX_TARGETS) {
            eligible.sort((a, b) => cache[a.target].attempted - cache[b.target].attempted);
        }
        const targets = eligible.slice(0, MAX_TARGETS);
        batch += 1;
        for (const entry of targets) cache[entry.target].attempted = batch;
        return targets;
    }

    function cachedQuestions() {
        /** @type {PhuxQuestion[]} */
        const questions = [];
        /** @type {Record<string, boolean>} */
        const seen = {};
        let pending = 0;
        const live = Object.keys(cache);
        for (const target of live) {
            const item = cache[target];
            if (!item.attempted || item.failed) pending += 1;
            for (const question of item.questions) {
                if (seen[question.key]) continue;
                seen[question.key] = true;
                questions.push(question);
            }
        }
        const message = pending ? `Question coverage incomplete: ${pending} of ${live.length} targets pending.` : "";
        return { questions, message };
    }

    /**
     * @param {boolean} deep
     * @returns {Promise<PhuxSnapshot>}
     */
    async function read(deep) {
        const settings = model.settings(executable.Get(), socket.Get());
        const listed = await run(settings, model.listArgs(settings));
        if (!listed.ok) {
            const why = model.unavailable(listed);
            return model.snapshot(why.status, why.message);
        }
        const fleet = model.readAgents(listed.stdout);
        if (!fleet) {
            return model.snapshot("error", "This phux prints an agent list this plugin cannot read.");
        }
        const origin = JSON.stringify(settings);
        if (origin !== source) {
            source = origin;
            cache = {};
            known = null;
        }
        const targets = questionBatch(fleet.agents, deep);
        const outputs = await Promise.all(
            [run(settings, model.approvalsArgs(settings))].concat(
                targets.map((entry) => pollQuestions(settings, entry.target))
            )
        );
        targets.forEach((entry, i) => {
            const out = outputs[i + 1];
            const item = cache[entry.target];
            const fresh = out && out.ok ? model.readQuestions(out.stdout, entry.target, entry.agent) : null;
            item.failed = fresh === null;
            if (fresh !== null) item.questions = fresh;
        });
        const { questions, message } = cachedQuestions();
        const approvals = outputs[0].ok ? model.readApprovals(outputs[0].stdout, System.Now()) : null;
        return {
            status: "ok",
            message,
            agents: fleet.agents,
            sessions: fleet.sessions,
            panes: fleet.panes,
            questions,
            approvals: approvals || [],
        };
    }

    /** @param {PhuxSnapshot} next */
    function announce(next) {
        /** @type {Record<string, boolean>} */
        const now = {};
        /** @type {string[]} */
        const fresh = [];
        for (const question of next.questions) {
            now[question.key] = true;
            if (known && !known[question.key]) fresh.push(`${question.agent}: ${question.text}`);
        }
        for (const approval of next.approvals) {
            now[approval.key] = true;
            if (known && !known[approval.key]) fresh.push(`${approval.requester} asks to ${approval.action}`);
        }
        if (next.status === "ok") known = now;
        if (fresh.length === 0 || notify.Get() !== true) return;
        Notifications.Notify({
            title: fresh.length === 1 ? "phux: an agent is waiting" : `phux: ${fresh.length} are waiting`,
            body: model.clean(fresh[0], 200),
        });
    }

    async function tick() {
        if (stopped) return;
        if (reading) {
            again = true;
            return;
        }
        timer = null;
        reading = true;
        reads += 1;
        try {
            const next = await read(reads % DEEP_EVERY === 1);
            if (stopped) return;
            announce(next);
            snapshot = next;
            publish();
        } catch (err) {
            Console.Error(`[phux] reading the fleet failed: ${err}`);
            snapshot = model.snapshot("error", "Reading phux failed. See the plugin console.");
            publish();
        }
        reading = false;
        if (again) {
            again = false;
            reads = 0;
            task.defer(tick);
            return;
        }
        timer = task.delay(INTERVAL[snapshot.status] || INTERVAL.error, tick);
    }

    // Reads now, deep, whatever the timer says: a window asked, or a setting changed.
    function refresh() {
        if (reading) {
            again = true;
            return;
        }
        if (timer != null) {
            task.cancel(timer);
            timer = null;
        }
        reads = 0;
        task.spawn(tick);
    }

    executable.Changed.Connect(refresh);
    socket.Changed.Connect(refresh);
    ctx.Disposing.Connect(() => {
        stopped = true;
        if (timer != null) task.cancel(timer);
    });

    publish();
    task.spawn(tick);
});
