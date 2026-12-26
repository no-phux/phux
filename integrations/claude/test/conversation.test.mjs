// Which conversation the agent in a pane has, as each of these agents tells it.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { driven, fakePhux } from "./hook-harness.mjs";

const DATA = { claude: "CLAUDE_PLUGIN_DATA", grok: "GROK_PLUGIN_DATA", codex: "PLUGIN_DATA" };

/** What each hook of `provider` says of sessions and records, in turn. */
async function said(provider, hooks) {
  const data = await mkdtemp(join(tmpdir(), "phux-conversation-"));
  try {
    const runs = hooks.map(([arm, id, opens = "", source = "-"]) => [arm, "{}", {
      FAKE_FIELDS: `${id} Event - - 0 - ${source}`,
      FAKE_SESSION: opens,
    }]);
    const env = { FAKE_FEATURES: '["resource_kinds"]', [DATA[provider]]: join(data, "of-it"), PHUX_AGENT_TRANSCRIPT: "0" };
    const script = fileURLToPath(new URL(`../../${provider}/scripts/phux-hook.sh`, import.meta.url));
    const lines = await driven(env, runs, script);
    const left = await readdir(join(data, "of-it"));
    const kept = /^agent (?:session|emit|clear)|^ask/;
    return { left, lines: lines.map((run) => run.filter((line) => kept.test(line)).map((line) => line.replace(/ --data .*/, ""))) };
  } finally {
    await rm(data, { recursive: true, force: true });
  }
}

const opens = (provider, id, at) => [`agent session open @42 --provider ${provider} --native-id=${id}`, `agent emit ${at} --type session_start`];

test("each hook speaks for the session that it opened, not for the pane", async () => {
  for (const provider of Object.keys(DATA)) {
    const { lines, left } = await said(provider, [
      ["start", "one", "@7", "startup"],
      ["start", "one", "@8", "compact"],
      ["working", "one"],
      ["done", "one"],
      ["clear", "one"],
    ]);
    assert.deepEqual(lines, [
      opens(provider, "one", "@7"),
      [],
      ["agent emit @7 --type prompt"],
      ["agent emit @7 --type stop"],
      ["agent emit @7 --type session_end", "agent session close @7", "agent clear @42"],
    ], provider);
    assert.deepEqual(left, [], `${provider} leaves nothing behind`);
  }
});

test("an agent that leaves a conversation without a word has the one it went to", async () => {
  for (const provider of ["codex", "grok"]) {
    const { lines } = await said(provider, [
      ["start", "one", "@7"],
      ["start", "two", "@8"],
      // Word of the one that is not on the screen any more.
      ["done", "one"],
      ["blocked", "one"],
      ["clear", "one"],
      ["done", "two"],
      // It went back.
      ["working", "one", "@9"],
      ["done", "one"],
    ]);
    const Name = provider === "codex" ? "Codex" : "Grok";
    assert.deepEqual(lines, [
      opens(provider, "one", "@7"),
      ["agent session close @7", ...opens(provider, "two", "@8")],
      [],
      [`ask @42 ${Name} needs attention`],
      [],
      ["agent emit @8 --type stop"],
      ["agent session close @8", ...opens(provider, "one", "@9"), "agent emit @9 --type prompt"],
      ["agent emit @9 --type stop"],
    ], provider);
  }
});

test("a second Claude in the pane has a session of its own", async () => {
  const { lines } = await said("claude", [
    ["start", "one", "@7"],
    ["start", "tool", "@8"],
    ["done", "tool"],
    ["clear", "tool"],
    ["done", "one"],
  ]);
  assert.deepEqual(lines, [
    opens("claude", "one", "@7"),
    opens("claude", "tool", "@8"),
    ["agent emit @8 --type stop"],
    ["agent emit @8 --type session_end", "agent session close @8", "agent clear @42"],
    ["agent emit @7 --type stop"],
  ]);
});

test("a server that all windows of Codex share says nothing of the pane it began in", async () => {
  const temp = await mkdtemp(join(tmpdir(), "phux-shared-"));
  try {
    const env = {
      ...process.env, PHUX_AGENT_PHUX_BIN: await fakePhux(temp), PHUX_TERMINAL_ID: "42", PHUX_AGENT_REPORTING: "1",
      PHUX_TEST_LOG: join(temp, "log"), FAKE_FIELDS: "one Event - - 0 - -",
    };
    const script = fileURLToPath(new URL("../../codex/scripts/phux-hook.sh", import.meta.url));
    const under = (...parent) => spawnSync("sh", ["-c", 'sh "$0" start; :', script, ...parent], { env, stdio: "ignore" });
    under("/opt/codex", "app-server", "--listen", "unix:");
    await assert.rejects(readFile(env.PHUX_TEST_LOG), "phux is not even asked");
    under("/opt/codex");
    assert.match(await readFile(env.PHUX_TEST_LOG, "utf8"), /agent set @42 --name codex/);
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
});

test("Grok's hooks for a conversation and its first prompt run at once and open one session", async () => {
  const temp = await mkdtemp(join(tmpdir(), "phux-at-once-"));
  try {
    const env = {
      ...process.env, TMPDIR: temp, PHUX_AGENT_PHUX_BIN: await fakePhux(temp), PHUX_TERMINAL_ID: "42", PHUX_AGENT_REPORTING: "1",
      PHUX_TEST_LOG: join(temp, "log"), FAKE_FEATURES: '["resource_kinds"]', FAKE_FIELDS: "one Event - - 0 - -", FAKE_SESSION: "@7",
      GROK_PLUGIN_DATA: join(temp, "of-it"), PHUX_AGENT_TRANSCRIPT: "0",
    };
    const script = fileURLToPath(new URL("../../grok/scripts/phux-hook.sh", import.meta.url));
    const hooks = ["start", "working"].map((arm) => spawn("sh", [script, arm], { env, stdio: "ignore" }));
    await Promise.all(hooks.map((hook) => once(hook, "exit")));
    const lines = (await readFile(env.PHUX_TEST_LOG, "utf8")).split("\n").filter((line) => /session|emit/.test(line));
    assert.deepEqual(lines, [...opens("grok", "one", "@7"), 'agent emit @7 --type prompt --data {"chars":0}']);
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
});
