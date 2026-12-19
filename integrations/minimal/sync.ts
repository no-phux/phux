// Joining boxes: list them with `min`, mint a ticket per box with `phux
// host ticket`, redeem it inside the box, and forget destroyed ones.

import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

import { exec, fail, phuxBin, phuxJson, saveFile, say, stateDir, warn } from "./run.ts";

export const LOADOUT = "phux";
const PREFIX = "min-";
const HOST_NAME = "host.min.internal";
const JOIN_SCRIPT = "phux server --ensure >/dev/null 2>&1; exec phux host join -";
const RETRY_MS = 30_000;
const REPROBE_MS = 5_000;

export type Box = { id: string; name?: string; status: string; project?: string };
export type Joined = { boxes: Record<string, string>; minted: Set<string> };

/** `explicit`, else `min` on PATH, else the installer's `~/.local/bin/min`. */
export function resolveMin(explicit?: string): string {
  const found = explicit ?? Bun.which("min") ?? join(process.env.HOME ?? "", ".local/bin/min");
  if (!existsSync(found) || !statSync(found).isFile()) {
    fail(
      explicit
        ? `${explicit} is not the Minimal CLI`
        : "the Minimal CLI `min` is not installed (curl -fsSL https://go.minimal.dev/stable | sh), or pass --min PATH",
    );
  }
  return resolve(found);
}

/** PATH with `min`'s own directory first: it starts its VM daemon from there. */
const minPath = (min: string) => [dirname(min), process.env.PATH ?? ""].filter(Boolean).join(":");

/** `{"sessions":[{"id","name","status","project_path"}]}`; rows without an id are skipped. */
export function parseSessions(body: string): Box[] {
  const doc = JSON.parse(body);
  if (!Array.isArray(doc?.sessions)) fail("`min session list --json` has no `sessions` array");
  return doc.sessions
    .filter((s: any) => typeof s?.id === "string" && s.id !== "")
    .map((s: any) => ({
      id: s.id,
      name: typeof s.name === "string" && s.name !== "" ? s.name : undefined,
      status: String(s.status ?? ""),
      project:
        typeof s.project_path === "string" && s.project_path !== "" ? s.project_path : undefined,
    }));
}

/**
 * `min-NAME`, NAME being the box's session name (else its id's first eight
 * characters) with each character a satellite name refuses replaced. A name
 * `taken` by another box gets the id prefix appended.
 */
export function satelliteName(box: Box, taken: Set<string>): string {
  const shortId = box.id.slice(0, 8);
  const base = box.name?.trim() || shortId;
  const clean = [...base]
    .map((c) => (/[/:\s\p{Cc}]/u.test(c) ? "-" : c))
    .slice(0, 200)
    .join("");
  const name = `${PREFIX}${clean}`;
  return taken.has(name) ? `${name}-${shortId}` : name;
}

/**
 * `HOST:PORT` boxes dial: `--hub`, else `host.min.internal` on the port of
 * the server's bound QUIC listener, which must accept on loopback because
 * that is where a box's traffic to `host.min.internal` arrives.
 */
export function hubEndpoint(explicit: string | undefined, status: any): string {
  if (explicit) return explicit;
  const quic = (status?.remote_listeners ?? []).find(
    (l: any) => l.transport === "quic" && l.bound && l.addr,
  );
  if (!quic) {
    fail(
      "this server has no QUIC listener; run the hub with one on loopback " +
        "(`phux service install --hub --quic 127.0.0.1:8788 --adopt`), or pass --hub HOST:PORT",
    );
  }
  const at = quic.addr.lastIndexOf(":");
  const host = quic.addr.slice(0, at).replace(/^\[|\]$/g, "");
  if (!["0.0.0.0", "::", "::1"].includes(host) && !host.startsWith("127.")) {
    fail(
      `this server's QUIC listener is bound to ${quic.addr} only, and a box reaches this machine on loopback; bind 0.0.0.0 or 127.0.0.1`,
    );
  }
  return `${HOST_NAME}:${quic.addr.slice(at + 1)}`;
}

// --- The joined-box record --------------------------------------------------

/**
 * `{"schema_version":1,"boxes":{"<session id>":"<satellite>"},"minted":[...]}`
 * under the phux state directory, the file `phux host minimal` kept. Every
 * name in `boxes` counts as minted, so a joined box can always be revoked.
 */
export function loadJoined(path: string): Joined {
  if (!existsSync(path)) return { boxes: {}, minted: new Set() };
  const doc = JSON.parse(readFileSync(path, "utf8"));
  const boxes: Record<string, string> = {};
  for (const [id, name] of Object.entries(doc.boxes ?? {}))
    if (typeof name === "string") boxes[id] = name;
  const minted = new Set<string>((doc.minted ?? []).filter((n: unknown) => typeof n === "string"));
  for (const name of Object.values(boxes)) minted.add(name);
  return { boxes, minted };
}

export function saveJoined(path: string, joined: Joined) {
  const doc = { schema_version: 1, boxes: joined.boxes, minted: [...joined.minted].sort() };
  saveFile(path, `${JSON.stringify(doc, null, 2)}\n`);
}

// --- Sync ---------------------------------------------------------------------

/** What `watch` remembers between passes, so a box is reported once and a failing one retried slowly. */
export class Memory {
  noPhux = new Map<string, number>();
  failed = new Map<string, { at: number; reason: string }>();
  waitsOn(id: string, now = Date.now()) {
    const probed = this.noPhux.get(id);
    const failed = this.failed.get(id);
    return (
      (probed !== undefined && now - probed < REPROBE_MS) ||
      (failed !== undefined && now - failed.at < RETRY_MS)
    );
  }
  /** `true` the first time a box has no phux, the one worth reporting. */
  lacksPhux(id: string) {
    const first = !this.noPhux.has(id);
    this.noPhux.set(id, Date.now());
    return first;
  }
  /** `true` when `reason` is new and worth reporting. */
  fail(id: string, reason: string) {
    const old = this.failed.get(id);
    this.failed.set(id, { at: Date.now(), reason });
    return old?.reason !== reason;
  }
  forgetGone(live: Set<string>) {
    for (const map of [this.noPhux, this.failed])
      for (const id of map.keys()) if (!live.has(id)) map.delete(id);
  }
}

export type Context = { min: string; hub: string; record: string };

export function context(opts: { min?: string; hub?: string }): Context {
  const min = resolveMin(opts.min);
  const status = opts.hub ? undefined : phuxJson(["status"], true);
  return { min, hub: hubEndpoint(opts.hub, status), record: join(stateDir(), "boxes.json") };
}

function minExec(
  ctx: Context,
  box: string,
  script: string,
  opts: { stdin?: string; timeoutMs: number },
) {
  return exec([ctx.min, "--no-input", "session", "exec", box, "sh", "-c", script], {
    ...opts,
    path: minPath(ctx.min),
  });
}

function sessions(ctx: Context): Box[] {
  const r = exec([ctx.min, "--no-input", "session", "list", "--json"], {
    timeoutMs: 30_000,
    path: minPath(ctx.min),
  });
  if (!r.ok) fail(`\`min session list\` failed: ${r.err}`);
  return parseSessions(r.out);
}

const satellites = (): string[] =>
  (phuxJson(["host", "ls", "--role", "satellite"]).hosts ?? []).map((h: any) => h.name);

/**
 * Remove a minted satellite's entry and revoke its credentials with `phux host
 * rm`. A satellite already gone is done. Throws when anything failed, so the
 * caller keeps the box recorded and the next pass retries.
 */
export function forget(satellite: string, minted: Set<string>) {
  if (!minted.has(satellite)) fail(`satellite ${satellite} was not minted here; leaving it`);
  if (!satellites().includes(satellite)) return;
  const removed = phuxJson(["host", "rm", satellite, "--role", "satellite"]);
  if (removed.revoked_credentials === undefined) {
    fail(`could not revoke ${satellite}'s credential; revoke it with \`phux workload revoke\``);
  }
}

/** One pass: forget destroyed boxes, then join each running box that has not joined. */
export function sync(ctx: Context, memory: Memory) {
  const boxes = sessions(ctx);
  const joined = loadJoined(ctx.record);
  const live = new Set(boxes.map((b) => b.id));
  memory.forgetGone(live);
  for (const [id, satellite] of Object.entries(joined.boxes)) {
    if (live.has(id)) continue;
    forget(satellite, joined.minted);
    delete joined.boxes[id];
    joined.minted.delete(satellite);
    saveJoined(ctx.record, joined);
    say(`${satellite}: box destroyed; removed it and revoked its credential`);
  }
  for (const box of boxes) {
    if (box.status === "active" && !joined.boxes[box.id] && !memory.waitsOn(box.id))
      admit(ctx, box, joined, memory);
  }
}

function admit(ctx: Context, box: Box, joined: Joined, memory: Memory) {
  if (!minExec(ctx, box.id, "command -v phux >/dev/null", { timeoutMs: 20_000 }).ok) {
    if (memory.lacksPhux(box.id)) {
      say(
        `${box.name ?? box.id}: box has no phux; activate it with the \`${LOADOUT}\` loadout to join it`,
      );
    }
    return;
  }
  memory.noPhux.delete(box.id);
  const satellite = satelliteName(box, new Set(Object.values(joined.boxes)));
  const reason = joinBox(ctx, box, satellite, joined);
  if (reason) {
    if (memory.fail(box.id, reason))
      warn(`${satellite}: could not join (retrying every 30s): ${reason}`);
    return;
  }
  memory.failed.delete(box.id);
  joined.boxes[box.id] = satellite;
  saveJoined(ctx.record, joined);
  say(`${satellite}: joined (panes appear as ${satellite}/@N)`);
  const opened = openSession(ctx, box, satellite);
  if (opened.ok) say(`${satellite}: session ${satellite} is a shell in the box`);
  else warn(`${satellite}: could not open its session here: ${opened.err}`);
}

/**
 * Mint `satellite`'s code and redeem it inside the box; the reason on
 * failure. A satellite this script did not mint is refused. A failed
 * delivery withdraws the ticket and the entry it registered.
 */
function joinBox(ctx: Context, box: Box, satellite: string, joined: Joined): string | undefined {
  try {
    if (!joined.minted.has(satellite) && satellites().includes(satellite)) {
      return `satellite ${satellite} already exists and was not minted by phux-minimal`;
    }
    const ticket = phuxJson(["host", "ticket", satellite, "--hub", ctx.hub, "--expires-in", "5m"]);
    joined.minted.add(satellite);
    saveJoined(ctx.record, joined);
    const r = minExec(ctx, box.id, JOIN_SCRIPT, {
      stdin: `${ticket.join_code}\n`,
      timeoutMs: 60_000,
    });
    if (r.ok) return undefined;
    withdraw(ctx, ticket.ticket_id, satellite, joined);
    return `${r.err} ${r.out.trim()}`.trim() || "`phux host join` in the box failed";
  } catch (error) {
    return (error as Error).message;
  }
}

function withdraw(ctx: Context, ticket: string, satellite: string, joined: Joined) {
  const revoked = exec([phuxBin(), "workload", "revoke", ticket]);
  if (!revoked.ok) warn(`${satellite}: could not withdraw ticket ${ticket} (${revoked.err})`);
  try {
    forget(satellite, joined.minted);
    joined.minted.delete(satellite);
    saveJoined(ctx.record, joined);
  } catch (error) {
    warn(`${satellite}: could not forget the failed join (${(error as Error).message})`);
  }
}

/**
 * Session `satellite` here, one ephemeral pane running `min session attach`
 * into the box, started in the directory the box was activated from.
 */
export function sessionArgs(min: string, box: Box, satellite: string): string[] {
  const args = ["new", "--json", "--ephemeral", "-s", satellite];
  if (box.project && existsSync(box.project) && statSync(box.project).isDirectory())
    args.push("-c", box.project);
  args.push("-e", `PATH=${minPath(min)}`, "--", min, "session", "attach", box.id);
  return args;
}

const openSession = (ctx: Context, box: Box, satellite: string) =>
  exec([phuxBin(), ...sessionArgs(ctx.min, box, satellite)]);

export async function watch(ctx: Context, seconds: number) {
  console.error(`phux-minimal: watching Minimal boxes every ${seconds}s; boxes dial ${ctx.hub}`);
  const memory = new Memory();
  let last: string | undefined;
  for (;;) {
    // A pass that fails (Minimal's daemon restarting) is reported once and retried.
    try {
      sync(ctx, memory);
      last = undefined;
    } catch (error) {
      const message = (error as Error).message;
      if (message !== last) warn(message);
      last = message;
    }
    await Bun.sleep(seconds * 1000);
  }
}
