// How each agent is set up in an empty home to ask the model on this machine,
// with the phux plugin of this checkout. No key here is one that works.
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { MODEL_PORT } from "./model.ts";

export const HOME = "/work/home";
export const PROJECT = `${HOME}/project`;
const MODEL = `http://127.0.0.1:${MODEL_PORT}`;
const KEY = "sk-ant-api03-for-a-model-on-this-machine-alone";

export interface Agent {
  /** Text on its first screen. */
  readonly ready: string;
  /** Its commands: a new conversation, a list of those before, and leave. */
  readonly fresh: string;
  readonly before: string;
  readonly quit: string;
  /** Another one of its kind that it runs as a tool. */
  readonly nested: string;
  /** False for one that runs every command without a question. */
  readonly asks?: false;
  /** What it asks before it works in a folder, and the keys for yes. */
  readonly trust?: readonly [string, ...string[]];
  /** This version of it does not write down what is said. */
  isSilent?(program: string): boolean;
  /** Write its settings. `program` is the real one, `plugins` this checkout's integrations. */
  prepare(program: string, plugins: string): void;
  /** From here on its windows share a server, as they do by themselves. */
  share?(): void;
}

export function write(file: string, content: string | object): void {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, typeof content === "string" ? content : JSON.stringify(content));
}

/** A program on the PATH in there, which runs `line`. */
export function command(name: string, line: string): void {
  const file = join("/work/bin", name);
  write(file, `#!/bin/sh\n${line}\n`);
  chmodSync(file, 0o755);
}

function run(program: string, ...args: string[]): void {
  const { status, stdout, stderr } = spawnSync(program, args, { encoding: "utf8" });
  if (status !== 0) throw new Error(`${program} ${args.join(" ")}: ${stdout}${stderr}`);
}

const claude: Agent = {
  ready: "? for shortcuts",
  fresh: "/clear",
  before: "/resume",
  quit: "/exit",
  nested: "claude -p 'say nested'",
  prepare(program, plugins) {
    const set = [
      "DISABLE_AUTOUPDATER=1 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 ENABLE_TOOL_SEARCH=false",
      `ANTHROPIC_BASE_URL=${MODEL} ANTHROPIC_API_KEY=${KEY} CLAUDE_CONFIG_DIR=${HOME}/.claude`,
    ].join(" ");
    command(
      "claude",
      `export ${set}\nexec ${program} --plugin-dir ${plugins}/claude --model haiku "$@"`,
    );
    write(`${HOME}/.claude/.claude.json`, {
      hasCompletedOnboarding: true,
      theme: "dark",
      customApiKeyResponses: { approved: [KEY.slice(-20)], rejected: [] },
      projects: {
        [PROJECT]: { hasTrustDialogAccepted: true, hasCompletedProjectOnboarding: true },
      },
    });
    const allow = ["Bash(sh /work/nested)"];
    write(`${HOME}/.claude/settings.json`, {
      permissions: { defaultMode: "default", disableAutoMode: "disable", allow },
    });
  },
};

const codex: Agent = {
  ready: "gpt-5 default",
  fresh: "/new",
  before: "/resume",
  quit: "/quit",
  nested: "codex exec --skip-git-repo-check 'say nested'",
  trust: ["Hooks need review", "2", "Enter"],
  prepare(program, plugins) {
    command("codex", `export OPENAI_API_KEY=x\nexec ${program} "$@"`);
    write(
      `${HOME}/.codex/config.toml`,
      `model = "gpt-5"
model_provider = "here"
approval_policy = "on-request"
sandbox_mode = "danger-full-access"
check_for_update_on_startup = false
[analytics]
enabled = false
[otel]
metrics_exporter = "none"
[features]
daemon_auto_start = false
[model_providers.here]
name = "here"
base_url = "${MODEL}/v1"
wire_api = "responses"
env_key = "OPENAI_API_KEY"
[projects."${PROJECT}"]
trust_level = "trusted"
`,
    );
    write(
      `${HOME}/.codex/rules/default.rules`,
      'prefix_rule(pattern = ["sh", "/work/asked"], decision = "prompt")\n',
    );
    run("codex", "plugin", "marketplace", "add", dirname(plugins));
    run("codex", "plugin", "add", "phux@phux");
  },
  share() {
    const config = `${HOME}/.codex/config.toml`;
    const own = readFileSync(config, "utf8");
    writeFileSync(
      config,
      own
        .replace("daemon_auto_start = false", "daemon_auto_start = true")
        // One that could change its own program does not say how to start it again.
        .replace("danger-full-access", "workspace-write"),
    );
  },
};

const grok: Agent = {
  ready: "Grok Build",
  fresh: "/new",
  before: "/resume",
  quit: "/exit",
  nested: "grok -p 'say nested'",
  trust: ["Do you trust", "y"],
  prepare(program, plugins) {
    command("grok", `export XAI_API_KEY=x\nexec ${program} "$@"`);
    write(
      `${HOME}/.grok/config.toml`,
      `[models]
default = "here"
[model.here]
model = "m"
name = "here"
base_url = "${MODEL}/v1"
api_key = "x"
api_backend = "chat_completions"
`,
    );
    run("grok", "plugin", "install", `${plugins}/grok`, "--trust");
  },
};

const versionOf = (program: string) =>
  spawnSync(program, ["--version"], { encoding: "utf8" }).stdout.trim();

const opencode: Agent = {
  ready: "Ask anything",
  fresh: "/new",
  before: "/sessions",
  quit: "/exit",
  nested: "opencode run 'say nested'",
  isSilent: (program) => versionOf(program).startsWith("1."),
  prepare(program, plugins) {
    const set =
      "OPENCODE_DISABLE_AUTOUPDATE=1 OPENCODE_DISABLE_MODELS_FETCH=1 OPENCODE_DISABLE_DEFAULT_PLUGINS=1";
    command("opencode", `export ${set}\nexec ${program} "$@"`);
    const said = versionOf(program);
    const isOld = said.startsWith("1.");
    const plugin = `${plugins}/opencode-v2`;
    const folder = `${HOME}/.config/opencode`;
    write(`${folder}/opencode.json`, {
      autoupdate: false,
      model: "here/m",
      small_model: "here/m",
      permission: { bash: { "*": "allow", "sh /work/asked": "ask" } },
      provider: {
        here: {
          npm: "@ai-sdk/openai-compatible",
          options: { baseURL: `${MODEL}/v1`, apiKey: "x" },
          models: { m: {} },
        },
      },
      ...(isOld ? { plugin: [`file://${plugin}/index.js`] } : { plugins: [{ package: plugin }] }),
    });
    if (!isOld) return;
    // 1.x waits for npm to install this one unless it is there.
    const needs = { dependencies: { "@opencode-ai/plugin": said } };
    write(`${folder}/package.json`, needs);
    write(`${folder}/package-lock.json`, { lockfileVersion: 3, packages: { "": needs } });
    write(`${folder}/node_modules/@opencode-ai/plugin/package.json`, { version: said });
  },
};

const PI = "PI_OFFLINE=1 PI_SKIP_VERSION_CHECK=1";
const pi: Agent = {
  ready: "/ commands",
  fresh: "/new",
  before: "/resume",
  quit: "/quit",
  nested: "pi -p 'say nested'",
  asks: false,
  prepare(program, plugins) {
    command("pi", `export ${PI}\nexec ${program} -e ${plugins}/pi "$@"`);
    const here = {
      baseUrl: `${MODEL}/v1`,
      api: "openai-completions",
      apiKey: "x",
      models: [{ id: "m" }],
    };
    write(`${HOME}/.pi/agent/models.json`, { providers: { here } });
    write(`${HOME}/.pi/agent/settings.json`, { defaultProvider: "here", defaultModel: "m" });
  },
};

const omp: Agent = {
  ready: "thinking effort",
  fresh: "/new",
  before: "/resume",
  quit: "/exit",
  nested: "omp -p 'say nested'",
  asks: false,
  prepare(program, plugins) {
    command("omp", `export ${PI}\nexec ${program} -e ${plugins}/omp "$@"`);
    write(
      `${HOME}/.omp/agent/models.yml`,
      `providers:
  here:
    baseUrl: ${MODEL}/v1
    api: openai-completions
    apiKey: x
    models:
      - id: m
        name: m
`,
    );
    write(`${HOME}/.omp/agent/config.yml`, "modelRoles:\n  default: here/m\nsetupVersion: 99\n");
  },
};

export const agents: Readonly<Record<string, Agent>> = { claude, codex, grok, opencode, pi, omp };
