// A stand-in for the OpenCode (Rune) plugin host, enough to load both halves of the plugin under
// Node: the two host modules, the `task` global, and the services the plugin asks for. It records
// what the plugin does instead of doing it.

const fs = require("node:fs");
const path = require("node:path");

const PLUGIN = path.join(__dirname, "..", "plugin");

function signal() {
    const listeners = [];
    return {
        Connect: (fn) => {
            listeners.push(fn);
            return { Disconnect: () => {} };
        },
        fire: (...args) => {
            for (const fn of listeners.slice()) fn(...args);
        },
    };
}

/** `ui.*`: every constructor returns `{ type, props, children }`, with a frozen style merged in. */
const ui = new Proxy(
    {},
    {
        get: (_target, type) => (...args) => {
            const node = { type, props: {}, children: [] };
            for (const arg of args) {
                if (Array.isArray(arg)) node.children = arg;
                else if (arg && typeof arg === "object") Object.assign(node.props, arg);
                else if (node.text === undefined) node.text = arg;
            }
            return node;
        },
    }
);

/** Every node of a tree, depth first. */
function walk(node, out = []) {
    if (!node) return out;
    out.push(node);
    for (const child of node.children || []) walk(child, out);
    return out;
}

function texts(node) {
    return walk(node)
        .filter((n) => n.type === "text")
        .map((n) => String(n.text));
}

function buttons(node) {
    return walk(node).filter((n) => n.type === "button");
}

/**
 * A host: `phux(args)` answers each process the plugin starts with `{ ok, stdout, stderr, ... }`.
 */
function create(phux) {
    const stores = {};
    const contracts = {};
    const contractChanged = signal();
    const host = {
        runs: [],
        notifications: [],
        toasts: [],
        opened: [],
        terminals: [],
        timers: [],
        routed: { id: "ses_1", directory: "/home/me/src/app" },
        terminalsAvailable: true,
        now: 1_000_000,
        phux,
    };
    let pending = [];

    const task = {
        spawn: (fn, ...args) => {
            pending.push(Promise.resolve().then(() => fn(...args)));
            return {};
        },
        defer: (fn, ...args) => task.spawn(fn, ...args),
        delay: (seconds, fn) => {
            const timer = { seconds, fn, cancelled: false };
            host.timers.push(timer);
            return timer;
        },
        cancel: (handle) => {
            handle.cancelled = true;
        },
    };

    /** Lets everything the plugin started finish. */
    host.settle = async () => {
        while (pending.length > 0) {
            const batch = pending;
            pending = [];
            await Promise.all(batch);
            await new Promise((resolve) => setImmediate(resolve));
        }
    };

    /** Runs the timer the app half last set, as the frame clock would. */
    host.tick = async () => {
        const timer = host.timers.filter((t) => !t.cancelled).pop();
        host.timers = [];
        if (timer) pending.push(Promise.resolve(timer.fn()));
        await host.settle();
    };

    function store(name, initial) {
        if (!stores[name]) {
            const changed = signal();
            let value = initial;
            let version = 0;
            stores[name] = {
                Get: () => value,
                Set: (next) => {
                    if (next === value) return;
                    value = next;
                    version += 1;
                    changed.fire(next);
                },
                Version: () => version,
                Changed: changed,
            };
        }
        return stores[name];
    }
    host.store = store;

    const services = {
        Process: {
            RunAsync: async (spec) => {
                host.runs.push(spec);
                const out = await host.phux(spec.args, spec);
                return { ok: false, stdout: "", stderr: "", timedOut: false, ...out };
            },
        },
        Store: { Value: store },
        Contracts: {
            Provide: (id, value) => {
                contracts[id] = { value, generation: (contracts[id] ? contracts[id].generation : 0) + 1 };
                contractChanged.fire("active");
                return {};
            },
            Use: (id) => ({
                State: () => (contracts[id] ? "active" : "missing"),
                Get: () => (contracts[id] ? contracts[id].value : null),
                Generation: () => (contracts[id] ? contracts[id].generation : 0),
                Changed: contractChanged,
            }),
        },
        Console: { Log: () => {}, Warn: () => {}, Error: (...args) => host.toasts.push(["console", ...args]) },
        Notifications: { Notify: (spec) => host.notifications.push(spec) },
        System: { Now: () => host.now, RandomId: () => "3f2b8c1e-9a4d-4e6f-8b7a-0c1d2e3f4a5b" },
        Toast: {
            Info: (title, detail) => host.toasts.push(["info", title, detail]),
            Success: (title, detail) => host.toasts.push(["success", title, detail]),
            Error: (title, detail) => host.toasts.push(["error", title, detail]),
        },
        Layout: {
            OpenPanel: (id, options) => host.opened.push([id, options]),
            TogglePanel: (id, options) => host.opened.push([id, options]),
        },
        Sessions: { Routed: () => host.routed },
        Terminal: {
            Available: () => host.terminalsAvailable,
            Attach: () => null,
            Create: (spec) => {
                if (host.terminalRefusal) throw new Error(host.terminalRefusal);
                const pty = {
                    Id: `pty_${host.terminals.length + 1}`,
                    Title: () => spec.title,
                    Running: () => !pty.closed,
                    Close: () => {
                        pty.closed = true;
                    },
                    // As the app builds it: the contract's `Exited` and `TitleChanged` are absent.
                    closed: false,
                    spec,
                };
                host.terminals.push(pty);
                return pty;
            },
        },
    };

    function context(half) {
        const added = { panels: {}, commands: {}, settings: {}, titlebar: {} };
        const disposing = signal();
        const ctx = {
            id: "phux",
            half,
            added,
            disposing,
            GetService: (name) => {
                if (!services[name]) throw new Error(`the test host has no ${name} service`);
                return services[name];
            },
            CreateSignal: () => {
                let version = 0;
                const inner = signal();
                return {
                    Fire: () => {
                        version += 1;
                        inner.fire();
                    },
                    Version: () => version,
                    Connect: inner.Connect,
                };
            },
            CreateEditor: (initial) => {
                let text = initial || "";
                return {
                    Text: () => text,
                    SetText: (next) => {
                        text = next;
                    },
                    Submitted: signal(),
                    FocusChanged: signal(),
                };
            },
            AddPanel: (spec) => (added.panels[spec.id] = spec),
            AddCommand: (spec) => (added.commands[spec.id] = spec),
            AddSetting: (spec) => (added.settings[spec.id] = spec),
            AddTitlebarItem: (spec) => (added.titlebar[spec.id] = spec),
            Disposing: disposing,
        };
        return ctx;
    }

    /** Loads a plugin file as the host does: CommonJS, with the host's modules and `task`. */
    function load(file) {
        const cache = {};
        const requireFrom = (id) => {
            if (id === "@opencode/plugin") {
                return { contract: "1.15", defineWindow: (setup) => setup, defineApp: (setup) => setup };
            }
            if (id === "@opencode/ui") return ui;
            if (!id.startsWith("./")) throw new Error(`a plugin may not require ${id}`);
            const name = id.slice(2).replace(/\.js$/, "") + ".js";
            if (!cache[name]) {
                const module = { exports: {} };
                cache[name] = module;
                const source = fs.readFileSync(path.join(PLUGIN, name), "utf8");
                new Function("require", "module", "exports", "task", source)(requireFrom, module, module.exports, task);
            }
            return cache[name].exports;
        };
        return requireFrom(`./${file}`);
    }

    /** Starts the app half, then a window half, and lets the first read finish. */
    host.start = async () => {
        host.app = context("app");
        load("app.js")(host.app);
        await host.settle();
        host.window = context("window");
        load("init.js")(host.window);
        await host.settle();
        return host;
    };

    /** The fleet panel's tree as the window draws it now. */
    host.panel = () => {
        const view = { Memo: (_key, _version, build) => build(), Handler: (fn) => fn };
        return host.window.added.panels.fleet.render(view, { sessionId: "ses_1", width: 360, height: 600 });
    };

    return host;
}

module.exports = { create, walk, texts, buttons, ui };
