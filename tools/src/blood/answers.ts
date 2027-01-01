// Whether the tools of `phux mcp` answer as their schemas say: each is called against a server of its own.
import { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { isTable, list, str, table, type Table } from "../lib/value.ts";
import { misfits } from "./schema.ts";

/** What only a person may do. */
const FOR_A_PERSON = ["phux_approve", "phux_relaunch"];

/** `as` is what the block, the mail or the claim that it makes is called in the calls after it. */
type Call = readonly [tool: string, given: Table, as?: string];

const [SHELL, OTHER, AGENT, READER, PAGE] = ["<1>", "<2>", "<3>", "<4>", "<5>"];
const [MAIL, CLAIM] = ["<mail>", "<claim>"];

/** A program that says itself that it is an agent and waits for a line. */
const READS = String.raw`printf '\033]7501;state=idle:app=mytool\033\\'; while read -r line; do :; done`;

/** Each tool with what it is given, in an order in which every one finds what it asks for. */
function calls(home: string): readonly Call[] {
  const at = { target: SHELL };
  const later = { idempotency_key: "0123456789abcdef".repeat(2) };
  return [
    ["phux_new", { name: "work", cwd: home }, SHELL],
    ["phux_spawn", { ...at, command: ["/bin/sh"], retain_secs: 60 }, OTHER],
    ["phux_ls", {}],
    ["phux_snapshot", at],
    ["phux_snapshot", { ...at, cells: true, scrollback: 10 }],
    ["phux_send_keys", { ...at, keys: ["true", "Enter"] }],
    ["phux_send_keys", { ...at, keys: ["Enter"], when_quiet: 0.1, timeout: 5 }],
    ["phux_send_keys", { ...at, ...later, keys: ["Enter"], background: true }],
    ["phux_operation_status", later],
    ["phux_paste", { ...at, text: "true", submit: true }],
    ["phux_upload", { ...at, path: join(home, "picture.png") }],
    ["phux_run", { ...at, command: "echo hi" }],
    ["phux_wait", { ...at, idle_ms: 50, timeout_secs: 5 }],
    ["phux_wait", { ...at, until: "never there", timeout_secs: 1 }],
    ["phux_watch", { ...at, timeout_secs: 1, max_events: 1 }],
    ["phux_launch", { list: true }],
    ["phux_status", {}],
    ["phux_doctor", {}],
    ["phux_whoami", {}],
    ["phux_approvals", {}],
    ["phux_plugin_profile", {}],
    ["phux_plugin_action", { plugin_id: "test", action_id: "says" }],
    ["phux_resource_show", at],
    ["phux_resource_methods", at],
    ["phux_git", { ...at, op: "status" }],
    ["phux_swap_pane", { first: SHELL, second: OTHER }],
    ["phux_insert_pane", { ...at, new_pane: OTHER }],
    ["phux_move_pane", { source: OTHER, ...at, direction: "vertical" }],
    ["phux_signal", { target: OTHER, signal: "kill", confirm: true }],
    ["phux_resource_wait", { target: OTHER, timeout_secs: 5 }],
    ["phux_rm", { target: OTHER, confirm: true }],
    ...agentCalls(at),
    ...workCalls(home),
    ["phux_show", { ...at, what: join(home, "page.md") }],
    ["phux_kill", { target: AGENT, confirm: true }],
    ["phux_rename", { session: "work", new_name: "play" }],
    ["phux_detach", { session: "play", confirm: true }],
  ];
}

function agentCalls(at: Table): readonly Call[] {
  const agent = { target: AGENT };
  const reader = { target: READER };
  const ask = { ...at, id: "a", question: "yes?", suggestions: ["yes", "no"] };
  return [
    ["phux_agent_set", { ...at, name: "one", kind: "claude" }],
    ["phux_ask", ask],
    ["phux_agent_answer", { ...at, id: "a", choice: 1 }],
    ["phux_agent_wait", { ...at, until: ["idle"], timeout_secs: 2 }],
    ["phux_agent_session_open", { ...at, provider: "claude", native_id: "n" }],
    ["phux_agent_emit", { ...at, type: "prompt", data: {} }],
    ["phux_agent_log", at],
    ["phux_agent_session_close", at],
    ["phux_agent_clear", at],
    ["phux_spawn", { ...at, command: ["/bin/sh"] }, AGENT],
    ["phux_agent_start", { ...agent, name: "two", kind: "claude", force: true }],
    ["phux_agent_list", {}],
    ["phux_agent_show", agent],
    ["phux_agent_explain", agent],
    ["phux_spawn", { ...at, command: ["/bin/sh", "-c", READS] }, READER],
    ["phux_agent_wait", { ...reader, until: ["idle"], timeout_secs: 20 }],
    ["phux_agent_send_keys", { ...reader, keys: ["a"] }],
    ["phux_agent_prompt", { ...reader, text: "b", until: ["idle"], timeout_secs: 2 }],
  ];
}

/** What agents write to each other, and which files they take. */
function workCalls(home: string): readonly Call[] {
  const [ann, ben] = [{ as: "ann" }, { as: "ben" }];
  return [
    ["phux_mail_send", { ...ann, to: ["ben"], thread: "a", message: "b" }, MAIL],
    ["phux_mail_read", { ...ben, peek: true }],
    ["phux_mail_ack", { ...ben, id: MAIL }],
    ["phux_claim_take", { ...ann, paths: [join(home, "page.md")], note: "why" }, CLAIM],
    ["phux_claim_take", { ...ben, paths: [home] }],
    ["phux_claim_list", {}],
    ["phux_claim_renew", { ...ann, fence: CLAIM }],
    ["phux_claim_release", { ...ann, fence: CLAIM }],
  ];
}

/** What the calls after it name by that answer. */
function made(answer: Table): unknown {
  const [claim] = list(table(answer["claim"])["claims"]);
  return answer["resource_id"] ?? table(answer["mail"])["id"] ?? table(claim)["fence"];
}

const HTML = "<!doctype html><button>press</button><input><p style='height:5000px'>";

/** What needs a browser. `HTML` is at `url`. */
function pageCalls(url: string): readonly Call[] {
  const at = { target: PAGE };
  return [
    ["phux_app_open", { name: "chrome", url }, PAGE],
    ["phux_tree_wait", { ...at, until: "press", timeout_secs: 20 }],
    ["phux_tree_wait", { ...at, until: "never there", timeout_secs: 1 }],
    ["phux_tree_snapshot", at],
    ["phux_surface_snapshot", at],
    ["phux_click_element", { ...at, name: "press", role: "button" }],
    ["phux_document_click", { ...at, x: 20, y: 20 }],
    ["phux_document_type", { ...at, text: "a" }],
    ["phux_document_key", { ...at, key: "Enter" }],
    ["phux_document_scroll", { ...at, dx: 0, dy: 70 }],
    ["phux_document_navigate", { ...at, url: `${url}?again` }],
    ["phux_app_close", { pane: PAGE, confirm: true }],
  ];
}

/** A plugin with an action, and an agent: a shell that is called as one. */
function furnish(home: string, browser: readonly string[]): void {
  const write = (name: string, text: string): void => {
    mkdirSync(dirname(join(home, name)), { recursive: true });
    writeFileSync(join(home, name), text);
  };
  write("picture.png", "no picture");
  write("page.md", "# A page\n");
  const manifest = join(home, "plugin/phux-plugin.toml");
  write(
    "plugin/phux-plugin.toml",
    `id = "test"\nname = "Test"\nversion = "0.0.1"\nmin_phux_version = "0.0.1"\n
[[actions]]\nid = "says"\ntitle = "Says"\ncommand = ["/bin/echo", "done"]\n`,
  );
  symlinkSync("/bin/sh", join(home, "claude"));
  write(
    "plugin/integrations/fake.toml",
    `id = "fake"\ndisplay_name = "Fake"\n
[agent_identity]\nname = "claude"\nkind = "claude"\n
[launch]\ncommand = [${JSON.stringify(join(home, "claude"))}, "-c", "while read line; do :; done"]\n`,
  );
  write(
    ".config/phux/config.toml",
    `[defaults]\nbrowser = ${JSON.stringify(browser)}\n
[[plugins]]\nmanifest = ${JSON.stringify(manifest)}\nenabled = true\n`,
  );
}

/** `phux mcp`, a question at a time. */
class Mcp {
  #asked = 0;
  #text = "";
  readonly #out: AsyncIterator<Uint8Array>;
  constructor(readonly program: Bun.Subprocess<"pipe", "pipe", "inherit">) {
    this.#out = program.stdout[Symbol.asyncIterator]();
  }

  /** What it says to that, or that it says nothing. */
  async ask(method: string, params: Table): Promise<Table> {
    const late = Bun.sleep(60_000).then(() => ({ isError: true, error: "no answer in a minute" }));
    return Promise.race([this.#answer(method, params), late]);
  }

  async #answer(method: string, params: Table): Promise<Table> {
    const id = ++this.#asked;
    await this.program.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    for (;;) {
      const said = table(JSON.parse(await this.#line()));
      if (said["id"] === id) return table(said["result"] ?? { isError: true, ...said });
    }
  }

  async #line(): Promise<string> {
    for (;;) {
      const end = this.#text.indexOf("\n");
      if (end >= 0) {
        const line = this.#text.slice(0, end);
        this.#text = this.#text.slice(end + 1);
        return line;
      }
      const next: IteratorResult<Uint8Array, unknown> = await this.#out.next();
      if (next.done === true) throw new Failure("phux mcp ended before it answered");
      this.#text += new TextDecoder().decode(next.value);
    }
  }
}

/** What each tool says that it answers. */
function promised(cli: string, env: Record<string, string>): ReadonlyMap<string, Table> {
  const said = Bun.spawnSync([cli, "mcp", "--schema"], { env, stderr: "inherit" });
  const tools = list(JSON.parse(said.stdout.toString())).filter(isTable);
  return new Map(
    tools.flatMap((tool) => {
      const schema = tool["outputSchema"];
      return isTable(schema) ? [[str(tool["name"]) ?? "", schema] as const] : [];
    }),
  );
}

async function answers(
  mcp: Mcp,
  called: readonly Call[],
  all: ReadonlyMap<string, Table>,
): Promise<string[]> {
  const out: string[] = [];
  await mcp.ask("initialize", {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "answers", version: "1" },
  });
  const blocks = new Map<unknown, unknown>();
  for (const [name, given, as] of called) {
    const words = Object.entries(given).map(([key, one]) => [key, blocks.get(one) ?? one] as const);
    const result = await mcp.ask("tools/call", { name, arguments: Object.fromEntries(words) });
    const answer = result["structuredContent"];
    const schema = all.get(name);
    if (as !== undefined) blocks.set(as, made(table(answer)) ?? as);
    if (schema === undefined) out.push(`${name} says nowhere what it answers`);
    else if (result["isError"] === true)
      out.push(`${name} did not work: ${JSON.stringify(answer ?? result).slice(0, 300)}`);
    else out.push(...misfits(schema, answer).map((why) => `${name}: ${why}`));
  }
  return out;
}

/** Call the tools of `cli` against `server`, and name each answer that is not as its schema says. */
export async function judgeAnswers(cli: string, server: string): Promise<number> {
  const home = mkdtempSync(join(tmpdir(), "phux-answers-"));
  const socket = join(home, "p.sock");
  const env = {
    HOME: home,
    PATH: "/usr/bin:/bin",
    SHELL: "/bin/sh",
    TERM: "xterm-256color",
    XDG_RUNTIME_DIR: home,
    PHUX_SOCKET: socket,
  };
  const browser = [process.env["CHROME"] ?? "", ...(process.env["CHROME_ARGS"] ?? "").split(" ")];
  const hasBrowser = browser[0] !== "";
  furnish(home, browser.filter(Boolean));
  Bun.spawnSync(["git", "init", "-q", home], { env });
  const site = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch: () => new Response(HTML, { headers: { "content-type": "text/html" } }),
  });
  const runs = Bun.spawn([server, "server", "--socket", socket], {
    env,
    stdout: Bun.file(join(home, "log")),
    stderr: Bun.file(join(home, "log")),
  });
  try {
    for (let n = 0; n < 200 && !existsSync(socket); n++) await Bun.sleep(50);
    const all = promised(cli, env);
    const pages = pageCalls(site.url.href);
    const called = [...calls(home), ...(hasBrowser ? pages : [])];
    const known = new Set([...FOR_A_PERSON, ...[...called, ...pages].map(([name]) => name)]);
    const left = [...all.keys()].filter((name) => !known.has(name));
    const mcp = new Mcp(
      Bun.spawn([cli, "mcp"], { env, stdin: "pipe", stdout: "pipe", stderr: "inherit" }),
    );
    const wrong = [
      ...left.map((name) => `${name} is not called here`),
      ...(await answers(mcp, called, all)),
    ];
    await mcp.program.stdin.end();
    await mcp.program.exited;
    console.log(`${new Set(called.map(([name]) => name)).size} of ${all.size} tools called`);
    if (!hasBrowser) console.log("name a browser with CHROME for those of pages");
    for (const why of wrong) console.log(`  ${why}`);
    return wrong.length > 0 ? 1 : 0;
  } finally {
    runs.kill();
    await runs.exited;
    await site.stop(true);
    rmSync(home, { recursive: true, force: true });
  }
}
