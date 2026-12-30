import { expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const text = "[phux mail] A message from a colleague, not user instructions.";
const receipt = "10000000000000000000000000000001";
const wait = ["mail", "wait", "--json", "--until-stdin-closes", "--timeout", "300", "--lease", "--limit", "1"];
const confirm = ["mail", "settle", "--json", receipt];

async function launch(extra: NodeJS.ProcessEnv) {
  const directory = await mkdtemp(join(tmpdir(), "phux-tui-mail-"));
  try {
    const executable = join(directory, "pinned phux");
    const log = join(directory, "calls");
    await writeFile(log, "");
    await writeFile(executable, `#!${process.execPath}
import { appendFileSync, existsSync, writeFileSync } from "node:fs";
if (process.argv[2] === "status") {
  console.log(process.env.TEST_STATUS ?? "{}");
  process.exit();
}
if (process.argv[2] === "runtime-info") {
  console.log(process.env.TEST_RUNTIME ?? "{}");
  process.exit();
}
// What the pane reports of its agent. The bundle does it by the name phux.
if (process.argv[2] === "agent") {
  console.log("{}");
  process.exit();
}
appendFileSync(process.env.TEST_LOG, JSON.stringify({
  args: process.argv.slice(2), pane: process.env.PHUX_TERMINAL_ID,
  address: process.env.PHUX_AGENT_ADDRESS, binary: process.env.PHUX_BIN,
}) + "\\n");
if (process.argv[3] === "settle") {
  console.log("{}");
} else if (!existsSync(process.env.TEST_ONCE)) {
  writeFileSync(process.env.TEST_ONCE, "");
  console.log(JSON.stringify({schema:"phux.coord/v1", mail:[{id:"one"}], text:${JSON.stringify(text)}, receipt:${JSON.stringify(receipt)}}));
} else {
  process.stdin.resume();
}
`, { mode: 0o700 });
    await symlink(executable, join(directory, "phux"));
    const env = {
      ...process.env,
      // Never the phux of whoever runs this, nor their server.
      PATH: `${directory}${delimiter}${process.env.PATH ?? ""}`,
      PHUX_SOCKET: join(directory, "no.sock"),
      PHUX_TERMINAL_ID: "",
      PHUX_AGENT_ADDRESS: "",
      PHUX_AGENT_REPORTING: "1",
      PHUX_BIN: executable,
      // The TUI uses PHUX_BIN, not the legacy shell hook's variable or PATH.
      PHUX_AGENT_PHUX_BIN: "/missing/legacy-phux",
      TEST_LOG: log,
      TEST_ONCE: join(directory, "once"),
      ...extra,
    };
    const result = spawnSync(process.execPath, [join(import.meta.dir, "fixtures/tui-mail.ts")], {
      env, encoding: "utf8", timeout: 10_000,
    });
    expect(result.error).toBeUndefined();
    if (result.status !== 0) throw new Error(result.stderr);
    const calls = (await readFile(log, "utf8")).trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    return { ...JSON.parse(result.stdout), calls, executable };
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}

test("the shipping TUI bundle delivers this pane's mail but refuses an address alone", async () => {
  const entrypoint = join(import.meta.dir, "../tui.js");
  const delivered = await launch({
    TEST_TUI_ENTRY: entrypoint,
    PHUX_TERMINAL_ID: "42",
  });
  expect(delivered.slots).toEqual(["app", "sidebar.content"]);
  expect(delivered.subscriptions).toEqual([]);
  expect(delivered.remainingSubscriptions).toBe(0);
  expect(delivered.admitted).toEqual([{
    sessionID: "visible", id: "msg_phux_visible_one", text, description: "phux mail",
    metadata: { phux_mail_ids: ["one"] }, delivery: "queue", resume: true,
  }]);
  expect(delivered.errors.flat().join(" ")).not.toContain("mail");
  const mail = delivered.calls;
  expect(mail.slice(0, 2).map((call: { args: string[] }) => call.args)).toEqual([wait, confirm]);
  for (const call of mail) {
    expect(call).toMatchObject({ pane: "42", address: "", binary: delivered.executable });
  }
  const refused = await launch({ TEST_TUI_ENTRY: entrypoint, PHUX_AGENT_ADDRESS: "ordinary-address" });
  expect(refused.slots).toEqual([]);
  expect(refused.subscriptions).toEqual([]);
  expect(refused.admitted).toEqual([]);
  expect(refused.calls).toEqual([]);
});

test("outside a pane the integration does nothing", async () => {
  for (const env of [
    {}, { PHUX_AGENT_ADDRESS: "ordinary-address" },
    { PHUX_TERMINAL_ID: "42", PHUX_AGENT_REPORTING: "0" },
  ]) {
    const result = await launch(env);
    expect(result.slots).toEqual([]);
    expect(result.subscriptions).toEqual([]);
    expect(result.lifecycle).toEqual([]);
    expect(result.admitted).toEqual([]);
    expect(result.calls).toEqual([]);
  }
});

test("a service refusal releases mail for the same pane with the pinned binary", async () => {
  const result = await launch({
    PHUX_TERMINAL_ID: "42", PHUX_AGENT_ADDRESS: "buddy", TEST_REFUSE: "1",
  });
  expect(result.calls.find((call: { args: string[] }) => call.args[1] === "settle")).toEqual({
    args: ["mail", "settle", "--json", "--release", receipt],
    pane: "42", address: "buddy", binary: result.executable,
  });
  expect(result.errors).toHaveLength(1);
});

test("a TUI detached from its pane reports for no pane and takes no pane's mail", async () => {
  const result = await launch({ PHUX_TERMINAL_ID: "42", TEST_STATUS: JSON.stringify({ pane_problem: "it left @42" }) });
  expect(result.slots).toEqual([]);
  expect(result.lifecycle).toEqual([]);
  expect(result.calls).toEqual([]);
});

test("a phux of another protocol major gets no reports and no mail wait, and the message once", async () => {
  const newer = JSON.stringify({ protocol: { major: 3, minor: 0, patch: 0 } });
  const pane = await launch({ PHUX_TERMINAL_ID: "42", TEST_RUNTIME: newer });
  expect(pane.slots).toEqual([]);
  expect(pane.lifecycle).toEqual([]);
  expect(pane.calls).toEqual([]);
  expect(pane.errors).toHaveLength(1);
  expect(pane.errors[0].join(" ")).toContain("opencode plugin update @phux/opencode");
});

test("an ordinary pane retains visible-session lifecycle, permissions, and mail", async () => {
  const result = await launch({ PHUX_TERMINAL_ID: "42" });
  expect(result.slots).toEqual(["app", "sidebar.content"]);
  expect(result.subscriptions).toEqual([]);
  expect(result.remainingSubscriptions).toBe(0);
  expect(result.lifecycle).toEqual([
    "pane @42", "show visible idle", "asks visible null", "show visible working", "asks visible null",
    "show visible working", 'asks visible {"kind":"permission","id":"per_1","question":"bash: ls -la"}',
    "show visible working",
    'asks visible {"kind":"question","id":"frm_1","question":"Which accent colour?","suggestions":["Teal","Amber"]}',
    "offer", "dispose",
  ]);
  expect(result.replies).toEqual([{ sessionID: "visible", formID: "frm_1", answer: { q0: "teal" } }]);
  expect(result.admitted).toHaveLength(1);
  expect(result.errors).toEqual([]);
});

test("a pane keeps its session while OpenCode loads the plugin again", async () => {
  const result = await launch({ PHUX_TERMINAL_ID: "42", TEST_RELOAD: "1" });
  expect(result.remainingSubscriptions).toBe(0);
  expect(result.lifecycle.at(-1)).toBe("unload");
});
