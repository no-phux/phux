// What holds on a computer that somebody manages, with a real policy: the server, and the commands that lead out of this
// computer. It is /etc/phux/policy.toml, and on a Mac what a profile says, whose folder may be there without one for phux.
// It is written with sudo, so this is for a runner of GitHub, which is thrown away.
import { existsSync } from "node:fs";
import { dirname } from "node:path";
import { TOML } from "bun";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { run } from "./packed.ts";
import { Machine } from "./policy-machine.ts";
import { same } from "./words-home.ts";

const IS_MAC = process.platform === "darwin";
const POLICY = IS_MAC
  ? "/Library/Managed Preferences/sh.phux.policy.plist"
  : "/etc/phux/policy.toml";
const PATH = { PATH: "/usr/bin:/bin" };
const IT = 'managed-by = "Example IT"\n';
const OFF = ["remote", "pairing", "relay", "forwarding", "update-check"];
const NONE = "allow-remote = maybe\n";
const FORBIDS = `${IT}websocket-origins = []\n${OFF.map((name) => `allow-${name} = false\n`).join("")}`;

/** Nobody is locked out of a computer that is not thrown away. */
function mayWrite(): void {
  const { GITHUB_ACTIONS, RUNNER_ENVIRONMENT } = process.env;
  if (GITHUB_ACTIONS !== "true" || RUNNER_ENVIRONMENT !== "github-hosted") {
    throw new Failure(`this writes ${POLICY}, so it runs only on a runner of GitHub`);
  }
  if (existsSync(POLICY)) throw new Failure(`${POLICY} is there already`);
}

async function root(...argv: string[]): Promise<void> {
  await run(["sudo", "-n", ...argv], PATH);
}

/** `text` is TOML, which a profile says in its own way. */
async function policy(m: Machine, text: string, mode = "644"): Promise<void> {
  const from = m.p.write(
    "policy",
    IS_MAC && text !== NONE ? JSON.stringify(TOML.parse(text)) : text,
  );
  if (IS_MAC && text !== NONE) await run(["plutil", "-convert", "xml1", from], PATH);
  await root("install", "-o", "root", "-m", mode, from, POLICY);
}

async function allowed(m: Machine, what: string): Promise<void> {
  await m.installs();
  await m.tailnet(what, "running");
  await m.looks(what, true);
  const server = await m.serves(what, "--quic", "127.0.0.1:0");
  await m.terminal(what);
  const minted = table(JSON.parse((await m.p.does("pair", "--json")).out));
  same(`phux pair, ${what}`, minted["schema_version"], 1);
  for (const way of ["-L", "-R"] as const) await m.ends((await m.carries(way)).one);
  await m.lends();
  await m.shows();
  await m.relays();
  await m.terminal(`${what}, with a relay`);
  await m.ends(server);
}

/** The policy counts from when it is written, also for what goes on already. */
async function meanwhile(m: Machine): Promise<void> {
  const server = await m.serves("before the policy changes");
  const ways = [await m.carries("-L"), await m.carries("-R")];
  await policy(m, `${IT}allow-forwarding = false\n`);
  for (const { asks } of ways) same("a connection that is forbidden by now", await asks(), "");
  await m.terminal("once the policy has changed");
  await policy(m, IT);
  for (const { asks } of ways) same("a connection that is allowed again", await asks(), "through");
  // The edge that says what is allowed comes back by itself.
  if ((await m.clears()) === 0) throw new Failure("there is no edge to take away");
  for (const { asks } of ways) same("a connection after a clearing", await asks(), "through");
  for (const { one } of ways) await m.ends(one);
  await m.ends(server);
}

async function forbidden(m: Machine, what: string, text: string, why: string): Promise<void> {
  await policy(m, text);
  const server = await m.serves(what);
  await m.terminal(what);
  await m.refuses(what, why);
  await m.ends(server);
}

/** None can begin with it. One that runs keeps its terminals, and lets nothing out. */
async function untrusted(m: Machine, what: string, text: string, mode: string): Promise<void> {
  await policy(m, IT);
  const server = await m.serves(what);
  await policy(m, text, mode);
  await m.terminal(what);
  await m.refuses(what, "policy");
  await m.ends(server);
  await m.servesNot(what, "can not be trusted");
  same(`phux policy, ${what}`, (await m.p.phux(["policy"])).code, 1);
}

export async function policyCheck(
  program: string,
  without: boolean,
  say: (line: string) => void,
): Promise<void> {
  if (!without) mayWrite();
  const m = new Machine(program);
  try {
    await m.begins();
    if (!without) await root("mkdir", "-p", dirname(POLICY));
    await allowed(m, "without a policy");
    say("ok  without a policy");
    if (without) return;

    await policy(m, IT);
    await allowed(m, "where all is allowed");
    say("ok  a policy that allows it");
    await meanwhile(m);
    say("ok  a policy that changes meanwhile");
    await forbidden(m, "where it is forbidden", FORBIDS, "Example IT");
    say("ok  a policy that forbids it");
    await forbidden(m, "where a newer phux is needed", `${IT}min-version = "99.0"\n`, "99.0");
    say("ok  a policy for a newer phux");
    await policy(m, `${IT}[network]\ndeny-transports = ["unix"]\n`);
    await m.servesNot("where none may run", "network.deny-transports");
    say("ok  a policy that lets no server run");
    await untrusted(m, "with a file that is no policy", NONE, "644");
    await untrusted(m, "with a file that others can write", IT, "666");
    await untrusted(m, "with a file that only root can read", IT, "600");
    say("ok  a policy that nobody can trust");
  } finally {
    await m.gone();
    if (!without) await root("rm", "-rf", IS_MAC ? POLICY : dirname(POLICY));
  }
}
