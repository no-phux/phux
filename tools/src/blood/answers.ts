// Whether the tools of `phux mcp` answer as their schemas say: each is called against a server of its own.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { isTable, list, str, table, type Table } from "../lib/value.ts";
import { misfits } from "./schema.ts";

/** Why some are not called: what they ask is not there. */
const NOT_CALLED: Readonly<Record<string, string>> = {
  phux_agent_answer: "needs an agent that asks something",
  phux_agent_prompt: "needs an agent",
  phux_agent_send_keys: "needs an agent",
  phux_agent_start: "needs an agent",
  phux_app_close: "needs a browser",
  phux_app_open: "needs a browser",
  phux_approve: "needs a question of the server",
  phux_click_element: "needs a page",
  phux_document_click: "needs a page",
  phux_document_key: "needs a page",
  phux_document_navigate: "needs a page",
  phux_document_scroll: "needs a page",
  phux_document_type: "needs a page",
  phux_operation_status: "its schema is the same text in both programs",
  phux_plugin_action: "needs a plugin",
  phux_relaunch: "only a person may",
  phux_show: "needs who shows documents",
  phux_surface_snapshot: "needs a page",
  phux_tree_snapshot: "needs a page",
  phux_tree_wait: "needs a page",
};

/** Each tool with what it is given, in an order in which every one finds what it asks for. */
function calls(home: string): readonly (readonly [string, Table])[] {
  const work = { target: "@2" };
  return [
    ["phux_new", { name: "work", cwd: home }],
    ["phux_spawn", { ...work, command: ["/bin/sh"], retain_secs: 60 }],
    ["phux_ls", {}],
    ["phux_snapshot", work],
    ["phux_snapshot", { ...work, cells: true, scrollback: 10 }],
    ["phux_send_keys", { target: "@2", keys: ["true", "Enter"] }],
    ["phux_send_keys", { target: "@2", keys: ["Enter"], when_quiet: 0.1, timeout: 5 }],
    ["phux_paste", { target: "@2", text: "true", submit: true }],
    ["phux_upload", { target: "@2", path: join(home, "picture.png") }],
    ["phux_run", { target: "@2", command: "echo hi" }],
    ["phux_wait", { target: "@2", idle_ms: 50, timeout_secs: 5 }],
    ["phux_wait", { target: "@2", until: "never there", timeout_secs: 1 }],
    ["phux_watch", { target: "@2", timeout_secs: 1, max_events: 1 }],
    ["phux_ask", { target: "@2", id: "a", question: "yes?" }],
    ["phux_launch", { list: true }],
    ["phux_status", {}],
    ["phux_doctor", {}],
    ["phux_whoami", {}],
    ["phux_approvals", {}],
    ["phux_plugin_profile", {}],
    ["phux_resource_show", { target: "@2" }],
    ["phux_resource_methods", { target: "@2" }],
    ["phux_git", { target: "@2", op: "status" }],
    ["phux_agent_set", { target: "@2", name: "one", kind: "claude" }],
    ["phux_agent_list", {}],
    ["phux_agent_show", { target: "@2" }],
    ["phux_agent_explain", { target: "@2" }],
    ["phux_agent_wait", { target: "@2", until: ["idle"], timeout_secs: 2 }],
    ["phux_agent_session_open", { target: "@2", provider: "claude", native_id: "n" }],
    ["phux_agent_emit", { target: "@2", type: "prompt", data: {} }],
    ["phux_agent_log", { target: "@2" }],
    ["phux_agent_session_close", { target: "@2" }],
    ["phux_agent_clear", { target: "@2" }],
    ["phux_swap_pane", { first: "@2", second: "@3" }],
    ["phux_insert_pane", { target: "@2", new_pane: "@3" }],
    ["phux_move_pane", { source: "@3", target: "@2", direction: "vertical" }],
    ["phux_signal", { target: "@3", signal: "kill", confirm: true }],
    ["phux_resource_wait", { target: "@3", timeout_secs: 5 }],
    ["phux_rm", { target: "@3", confirm: true }],
    ["phux_kill", { target: "@2", confirm: true }],
    ["phux_rename", { session: "work", new_name: "play" }],
    ["phux_detach", { session: "play", confirm: true }],
  ];
}

/** `phux mcp`, a question at a time. */
class Mcp {
  #asked = 0;
  #text = "";
  readonly #out: AsyncIterator<Uint8Array>;
  constructor(readonly program: Bun.Subprocess<"pipe", "pipe", "inherit">) {
    this.#out = program.stdout[Symbol.asyncIterator]();
  }

  async ask(method: string, params: Table): Promise<Table> {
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

async function answers(mcp: Mcp, home: string, all: ReadonlyMap<string, Table>): Promise<string[]> {
  const out: string[] = [];
  await mcp.ask("initialize", {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "answers", version: "1" },
  });
  for (const [name, given] of calls(home)) {
    const result = await mcp.ask("tools/call", { name, arguments: given });
    const answer = result["structuredContent"];
    const schema = all.get(name);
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
  mkdirSync(join(home, ".config"));
  writeFileSync(join(home, "picture.png"), "no picture");
  Bun.spawnSync(["git", "init", "-q", home], { env });
  const runs = Bun.spawn([server, "server", "--socket", socket], {
    env,
    stdout: Bun.file(join(home, "log")),
    stderr: Bun.file(join(home, "log")),
  });
  try {
    for (let n = 0; n < 200 && !existsSync(socket); n++) await Bun.sleep(50);
    const all = promised(cli, env);
    const called = new Set(calls(home).map(([name]) => name));
    const left = [...all.keys()].filter((name) => !called.has(name) && !(name in NOT_CALLED));
    const mcp = new Mcp(
      Bun.spawn([cli, "mcp"], { env, stdin: "pipe", stdout: "pipe", stderr: "inherit" }),
    );
    const wrong = [
      ...left.map((name) => `${name} is not called here`),
      ...(await answers(mcp, home, all)),
    ];
    await mcp.program.stdin.end();
    await mcp.program.exited;
    console.log(`${called.size} tools called, ${Object.keys(NOT_CALLED).length} not`);
    for (const why of wrong) console.log(`  ${why}`);
    return wrong.length > 0 ? 1 : 0;
  } finally {
    runs.kill();
    await runs.exited;
    rmSync(home, { recursive: true, force: true });
  }
}
