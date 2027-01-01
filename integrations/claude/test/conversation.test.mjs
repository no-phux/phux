// Which conversation the agent in a pane has, as each of these agents tells it.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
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
      [`ask --for-program @42 ${Name} needs attention`],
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

/** Runs each hook of one agent against a pane that keeps its record. */
async function inPane(provider, body, more = {}) {
  const temp = await mkdtemp(join(tmpdir(), "phux-pane-"));
  try {
    const data = join(temp, "of-it");
    const env = {
      ...process.env, TMPDIR: temp, PHUX_AGENT_PHUX_BIN: await fakePhux(temp), PHUX_TERMINAL_ID: "42", PHUX_AGENT_REPORTING: "1",
      PHUX_TEST_LOG: join(temp, "log"), FAKE_FEATURES: '["resource_kinds"]', FAKE_SESSION: "@7",
      PHUX_AGENT_TRANSCRIPT: "0", FAKE_HANGS: join(temp, "hangs"), FAKE_NAMES: join(temp, "names"), ...more,
    };
    const script = fileURLToPath(new URL(`../../${provider}/scripts/phux-hook.sh`, import.meta.url));
    const hook = (arm) => spawnSync("sh", [script, arm], {
      env: { ...env, [DATA[provider]]: data, FAKE_FIELDS: "one Event - - 0 - -" }, stdio: "ignore",
    });
    const calls = async () => (await readFile(env.PHUX_TEST_LOG, "utf8").catch(() => "")).trim().split("\n");
    await body({ env: { ...env, [DATA[provider]]: data }, calls, data, hook });
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}

test("a server that hangs is not asked again for every tool", async () => {
  for (const provider of Object.keys(DATA)) {
    await inPane(provider, async ({ env, calls, hook }) => {
      await writeFile(env.FAKE_HANGS, "");
      for (const arm of ["working", "tool-start", "tool-end"]) await hook(arm);
      if (provider !== "codex") {
        const mail = fileURLToPath(new URL(`../../${provider}/scripts/phux-mail.sh`, import.meta.url));
        spawnSync("sh", [mail, "PostToolUse"], { env, stdio: "ignore" });
      }
      assert.deepEqual(await calls(), ["status --json"], provider);
      await rm(env.FAKE_HANGS);
      await hook("working");
      assert.equal((await calls()).length, 1, `${provider} asks no sooner`);
      // The end of a turn asks it, and then the next one does.
      await hook("done");
      const before = (await calls()).length;
      await hook("working");
      assert.ok((await calls()).length > before, `${provider} reports again`);
    });
  }
});

/** What each hook sends about the pane's name, on a server of this protocol. */
test("a hook names the pane as its agent, and after each turn again only on 2.0", async () => {
  for (const provider of Object.keys(DATA)) {
    for (const [major, again] of [[1, []], [2, [`set ${provider}`]]]) {
      await inPane(provider, async ({ env, data, hook }) => {
        await mkdir(data, { recursive: true });
        // What one left that was killed goes at the next start.
        await writeFile(join(data, "pane-42-99999999-old"), "@3\n");
        for (const arm of ["start", "working", "done", "clear"]) await hook(arm);
        const told = (await readFile(env.FAKE_NAMES, "utf8")).trim().split("\n");
        assert.deepEqual(told, [`set ${provider}`, ...again, "clear"].map((what) => `${provider}: ${what}`));
        assert.deepEqual(await readdir(data), []);
      }, { FAKE_STATUS: `,"client_protocol":{"major":${major}}` });
    }
  }
});

test("a prompt that does not say its conversation is in the one that is there", async () => {
  for (const provider of ["codex", "grok"]) {
    const { lines } = await said(provider, [["start", "one", "@7"], ["working", "-"], ["done", "one"]]);
    assert.deepEqual(lines, [opens(provider, "one", "@7"), ["agent emit @7 --type prompt"], ["agent emit @7 --type stop"]], provider);
  }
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
    under("/opt/codex", "explain codex app-server flags");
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

test("a dialog is heard of if phux cannot type its answer", async () => {
  for (const [provider, name] of [["claude", "Claude"], ["grok", "Grok"], ["codex", "Codex"]]) {
    const hookScript = fileURLToPath(new URL(`../../${provider}/scripts/phux-hook.sh`, import.meta.url));
    const env = { FAKE_FEATURES: "[]", FAKE_FIELDS: "" };
    const [old, refused, hung] = await driven(env, [
      ["blocked", "{}", { FAKE_DIALOG: "2" }],
      ["blocked", "{}", { FAKE_DIALOG: "1" }],
      ["blocked", "{}", { FAKE_DIALOG: "4" }],
    ], hookScript);
    assert.equal(old.at(-1), `ask @42 ${name} needs attention`, "a phux before that");
    assert.equal(refused.at(-1), `notify --pane @42 ${name} needs attention`);
    assert.equal(hung.at(-1), `ask --for-program @42 ${name} needs attention`, "it is not kept waiting twice");
  }
});
