#!/usr/bin/env bun
// Join Minimal (https://minimal.dev) boxes to this phux hub as satellites,
// through public phux commands only: `phux host ticket`, `phux host join`
// inside the box, `phux host rm`, `phux workload revoke`, and `phux new`.
//
// A box cannot be dialed, but it reaches this machine's loopback as
// `host.min.internal`. `setup` writes a Minimal loadout that copies a Linux
// phux into every box and installs a per-user service running `watch`.
// `sync` (and `watch`, its loop) mints a single-use ticket for each running
// box that has not joined and hands the join code to `phux host join -`
// inside the box over stdin. A destroyed box's satellite goes with it.

import {
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";

const LOADOUT = "phux";
const PREFIX = "min-";
const HOST_NAME = "host.min.internal";
const JOIN_SCRIPT = "phux server --ensure >/dev/null 2>&1; exec phux host join -";
const RETRY_MS = 30_000;
const REPROBE_MS = 5_000;
const INSTALLER = "https://phux.sh/install";

export type Box = { id: string; name?: string; status: string; project?: string };
export type Joined = { boxes: Record<string, string>; minted: Set<string> };
type Result = { ok: boolean; out: string; err: string };

const say = (line: string) => console.log(line);
const warn = (line: string) => console.error(`phux-minimal: ${line}`);
const fail = (line: string): never => {
  throw new Error(line);
};

function exec(
  argv: string[],
  opts: { stdin?: string; timeoutMs?: number; path?: string } = {},
): Result {
  try {
    const env = opts.path ? { ...process.env, PATH: opts.path } : process.env;
    const child = Bun.spawnSync(argv, {
      stdin: opts.stdin === undefined ? "ignore" : Buffer.from(opts.stdin),
      stdout: "pipe",
      stderr: "pipe",
      timeout: opts.timeoutMs,
      env,
    });
    const err = child.exitedDueToTimeout
      ? `\`${argv.slice(0, 4).join(" ")}\` took longer than ${(opts.timeoutMs ?? 0) / 1000}s and was stopped`
      : child.stderr.toString().trim();
    return { ok: child.exitCode === 0, out: child.stdout.toString(), err };
  } catch (error) {
    return { ok: false, out: "", err: `could not run ${argv[0]}: ${error}` };
  }
}

/** `phux ARGS --json`, parsed; throws with phux's own error otherwise. */
function phuxJson(args: string[], allowFailure = false): any {
  const r = exec([phuxBin(), ...args, "--json"]);
  if (!r.ok && !allowFailure) fail(r.err || r.out.trim() || `\`phux ${args.join(" ")}\` failed`);
  try {
    return JSON.parse(r.out);
  } catch {
    return fail(r.err || `\`phux ${args.join(" ")} --json\` printed something else`);
  }
}

const phuxBin = () => process.env.MINIMAL_PHUX_BIN ?? "phux";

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

function writeAtomic(path: string, body: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(`${path}.tmp`, body);
  renameSync(`${path}.tmp`, path);
}

export function saveJoined(path: string, joined: Joined) {
  const doc = { schema_version: 1, boxes: joined.boxes, minted: [...joined.minted].sort() };
  writeAtomic(path, `${JSON.stringify(doc, null, 2)}\n`);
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

export function context(opts: Opts): Context {
  const min = resolveMin(opts.min);
  const status = opts.hub ? undefined : phuxJson(["status"], true);
  return { min, hub: hubEndpoint(opts.hub, status), record: join(stateDir(), "boxes.json") };
}

/** `<phux state dir>/minimal`, so each phux profile has its own. */
const stateDir = () => join(phuxJson(["logs"]).state_dir, "minimal");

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

async function watch(ctx: Context, seconds: number) {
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

// --- Minimal's files ------------------------------------------------------------

/** `$XDG_CONFIG_HOME/minimal` when absolute, else `~/.config/minimal`, on every platform. */
export function minimalDir(): string {
  const xdg = process.env.XDG_CONFIG_HOME;
  return join(xdg && isAbsolute(xdg) ? xdg : join(process.env.HOME ?? "", ".config"), "minimal");
}

/**
 * The loadout: the Linux phux at `binary` lands on the box's PATH, and
 * activation starts its server so the join finds one running.
 */
export function renderLoadout(binary: string): string {
  return `# Written by phux-minimal setup, which rewrites it; remove it with phux-minimal remove.
description = "phux: this box joins your phux hub as a satellite"
patches = [
    { dest = ".local/bin/phux", source = ${JSON.stringify(binary)} },
]

[[lifecycle_hooks]]
description = "start phux so the hub can adopt this box"
on_activate = { type = "inline", value = "phux server --ensure >/dev/null 2>&1 || true" }
`;
}

const DEFAULTS = /^(\s*default_loadouts\s*=\s*\[)([^\]\n]*)(\].*)$/m;

/**
 * `config.toml` with `name` added to (`add`) or dropped from
 * `[loadouts].default_loadouts`, the rest of the file kept; `undefined`
 * when nothing changes. Throws on a shape this edit cannot make safely.
 */
export function editDefaults(text: string, name: string, add: boolean): string | undefined {
  const current: unknown = (Bun.TOML.parse(text) as any).loadouts?.default_loadouts;
  if (current !== undefined && !Array.isArray(current))
    fail("`[loadouts].default_loadouts` must be an array");
  const list = (current ?? []) as unknown[];
  if (list.includes(name) === add) return undefined;
  if (current === undefined) {
    if (/^\s*\[loadouts\]\s*$/m.test(text))
      return text.replace(/^(\s*\[loadouts\]\s*)$/m, `$1\ndefault_loadouts = ["${name}"]`);
    if (/^\s*loadouts\s*[.=]/m.test(text))
      fail("add the loadout to `[loadouts].default_loadouts` by hand");
    return `${text}${text === "" || text.endsWith("\n") ? "" : "\n"}\n[loadouts]\ndefault_loadouts = ["${name}"]\n`;
  }
  if (!DEFAULTS.test(text))
    fail(`edit \`[loadouts].default_loadouts\` by hand to ${add ? "add" : "drop"} "${name}"`);
  const next = add ? [...list, name] : list.filter((n) => n !== name);
  return text.replace(
    DEFAULTS,
    (_, head, _items, tail) => `${head}${next.map((n) => JSON.stringify(n)).join(", ")}${tail}`,
  );
}

function installLoadout(binary: string) {
  const dir = minimalDir();
  const flat = join(dir, "loadouts", `${LOADOUT}.toml`);
  if (existsSync(flat))
    fail(
      `${flat} already defines a \`${LOADOUT}\` loadout; move it aside so this one can be written`,
    );
  const file = join(dir, "loadouts", LOADOUT, "loadout.toml");
  writeAtomic(file, renderLoadout(binary));
  say(`Wrote the \`${LOADOUT}\` Minimal loadout: ${file}`);
  say(`  boxes get ${binary}`);
  const config = join(dir, "config.toml");
  const edited = editDefaults(
    existsSync(config) ? readFileSync(config, "utf8") : "",
    LOADOUT,
    true,
  );
  if (edited !== undefined) {
    writeAtomic(config, edited);
    say(`Added \`${LOADOUT}\` to default_loadouts in ${config}`);
  }
}

function removeLoadout() {
  const dir = minimalDir();
  const tree = join(dir, "loadouts", LOADOUT);
  const config = join(dir, "config.toml");
  let removed = existsSync(join(tree, "loadout.toml"));
  if (removed) rmSync(tree, { recursive: true });
  const edited = existsSync(config)
    ? editDefaults(readFileSync(config, "utf8"), LOADOUT, false)
    : undefined;
  if (edited !== undefined) {
    writeAtomic(config, edited);
    removed = true;
  }
  if (removed) say(`Removed the \`${LOADOUT}\` Minimal loadout and its default_loadouts entry`);
}

/**
 * The Linux phux boxes get: `--box-phux`, the `phux` on PATH on Linux, else
 * this hub's own version for Linux, fetched with the official installer
 * (which verifies its checksum) into a per-version cache.
 */
function boxBinary(explicit: string | undefined): string {
  if (explicit) {
    if (!existsSync(explicit) || !statSync(explicit).isFile())
      fail(`--box-phux ${explicit} is not a file`);
    return resolve(explicit);
  }
  if (process.platform === "linux")
    return realpathSync(Bun.which(phuxBin()) ?? fail("phux is not on PATH"));
  const version = phuxJson(["version"]).client.version;
  const arch = process.arch === "arm64" ? "arm64" : "x86_64";
  const dir = join(stateDir(), `linux-${arch}-${version}`);
  const binary = join(dir, "phux");
  if (existsSync(binary)) return binary;
  // ponytail: a stable version pin; a next or source build passes --box-phux.
  say(`Downloading phux ${version} for Linux ${arch} boxes`);
  const flags = [
    "--os",
    "linux",
    "--arch",
    arch,
    "--version",
    version,
    "--install-dir",
    dir,
    "--no-modify-path",
    "--no-service",
  ];
  const r = exec(["sh", "-c", 'curl -fsSL "$0" | sh -s -- "$@"', INSTALLER, ...flags]);
  if (!r.ok || !existsSync(binary)) fail(`could not download phux ${version} for Linux: ${r.err}`);
  return binary;
}

// --- The watcher service ------------------------------------------------------

const CARRIED_ENV = [
  "HOME",
  "PATH",
  "PHUX_SOCKET",
  "PHUX_PROFILE",
  "MINIMAL_PHUX_BIN",
  "XDG_CONFIG_HOME",
  "XDG_STATE_HOME",
  "XDG_DATA_HOME",
  "XDG_RUNTIME_DIR",
  "TMPDIR",
];

export type Unit = { label: string; argv: string[]; env: [string, string][]; log: string };

/** `sh.phux.minimal`, or `sh.phux.minimal.PROFILE` off the default profile: the label `phux host minimal` used. */
function label() {
  const profile = process.env.PHUX_PROFILE;
  return profile && profile !== "default" ? `sh.phux.minimal.${profile}` : "sh.phux.minimal";
}

const xml = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const systemdQuote = (s: string) =>
  `"${s.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/%/g, "%%").replace(/\$/g, "$$$$")}"`;

export function renderPlist(unit: Unit): string {
  const env = unit.env.length
    ? `  <key>EnvironmentVariables</key>\n  <dict>\n${unit.env
        .map(([k, v]) => `    <key>${xml(k)}</key>\n    <string>${xml(v)}</string>\n`)
        .join("")}  </dict>\n`
    : "";
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <!-- Generated by phux-minimal setup; phux-minimal remove deletes it. -->
  <key>Label</key>
  <string>${xml(unit.label)}</string>
  <key>ProgramArguments</key>
  <array>
${unit.argv.map((a) => `    <string>${xml(a)}</string>\n`).join("")}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>10</integer>
${env}  <key>StandardOutPath</key>
  <string>${xml(unit.log)}</string>
  <key>StandardErrorPath</key>
  <string>${xml(unit.log)}</string>
</dict>
</plist>
`;
}

export function renderSystemd(unit: Unit): string {
  return `# Generated by phux-minimal setup; phux-minimal remove deletes it.
[Unit]
Description=phux: join Minimal boxes to this hub

[Service]
ExecStart=${unit.argv.map(systemdQuote).join(" ")}
${unit.env.map(([k, v]) => `Environment=${systemdQuote(`${k}=${v}`)}\n`).join("")}Restart=always
RestartSec=10
StandardOutput=append:${unit.log}
StandardError=append:${unit.log}

[Install]
WantedBy=default.target
`;
}

function unitPath(name: string): string {
  const home = process.env.HOME ?? fail("HOME is not set");
  if (process.platform === "darwin") return join(home, "Library/LaunchAgents", `${name}.plist`);
  if (process.platform === "linux")
    return join(home, ".config/systemd/user", `${name.replaceAll(".", "-")}.service`);
  return fail("no service manager on this platform; run `phux-minimal watch` yourself");
}

const launchdDomain = () => `gui/${process.getuid?.()}`;

function must(argv: string[]) {
  const r = exec(argv);
  if (!r.ok) fail(`\`${argv.join(" ")}\` failed: ${r.err}`);
}

function installService(opts: Opts, min: string): string {
  const name = label();
  const path = unitPath(name);
  const argv = [
    process.execPath,
    resolve(import.meta.path),
    "watch",
    "--min",
    min,
    ...(opts.hub ? ["--hub", opts.hub] : []),
  ];
  const env = CARRIED_ENV.flatMap((k): [string, string][] =>
    process.env[k] ? [[k, process.env[k]!]] : [],
  );
  const unit = { label: name, argv, env, log: join(stateDir(), "watch.log") };
  mkdirSync(dirname(unit.log), { recursive: true });
  if (process.platform === "darwin") {
    writeAtomic(path, renderPlist(unit));
    exec(["launchctl", "bootout", `${launchdDomain()}/${name}`]); // fails harmlessly when nothing is loaded
    must(["launchctl", "bootstrap", launchdDomain(), path]);
  } else {
    writeAtomic(path, renderSystemd(unit));
    const file = path.slice(path.lastIndexOf("/") + 1);
    must(["systemctl", "--user", "daemon-reload"]);
    must(["systemctl", "--user", "enable", file]);
    must(["systemctl", "--user", "restart", file]);
  }
  return path;
}

function uninstallService() {
  if (process.platform !== "darwin" && process.platform !== "linux") return;
  const name = label();
  const path = unitPath(name);
  if (!existsSync(path)) return;
  if (process.platform === "darwin") exec(["launchctl", "bootout", `${launchdDomain()}/${name}`]);
  else exec(["systemctl", "--user", "disable", "--now", path.slice(path.lastIndexOf("/") + 1)]);
  rmSync(path);
  if (process.platform === "linux") exec(["systemctl", "--user", "daemon-reload"]);
  say(`Removed the watcher service ${path}`);
}

// --- Verbs ----------------------------------------------------------------------

type Opts = {
  hub?: string;
  min?: string;
  boxPhux?: string;
  noService?: boolean;
  interval?: number;
};

function setup(opts: Opts) {
  const ctx = context(opts);
  installLoadout(boxBinary(opts.boxPhux));
  const status = phuxJson(["status"], true);
  if (status.hub !== true) {
    warn(
      "this server is not running as a hub; make it one with `phux service install --hub --quic 127.0.0.1:8788 --adopt` (keep any other listener flags its unit has)",
    );
  }
  const unit = opts.noService ? undefined : installService(opts, ctx.min);
  say(
    unit
      ? `Watcher service installed: ${unit}`
      : "Skipped the watcher service; run `phux-minimal watch` to join boxes.",
  );
  say("");
  say(`Boxes dial ${ctx.hub}. Every \`min session activate\` now joins this hub:`);
  say("  phux ls          lists each box's sessions under min-NAME");
  say("  phux attach min-NAME/@1, or the desktop app, opens its panes");
  // The service's first pass joins the boxes already running; a pass here would race it.
  if (!unit) sync(ctx, new Memory());
}

function remove() {
  uninstallService();
  removeLoadout();
  const record = join(stateDir(), "boxes.json");
  const joined = loadJoined(record);
  for (const satellite of [...joined.minted]) {
    forget(satellite, joined.minted);
    for (const [id, name] of Object.entries(joined.boxes))
      if (name === satellite) delete joined.boxes[id];
    joined.minted.delete(satellite);
    saveJoined(record, joined);
    say(`${satellite}: removed and revoked`);
  }
}

const USAGE = `Usage: phux-minimal <setup|sync|watch|remove> [flags]

  setup   Write the phux Minimal loadout, make it a default, and install a
          per-user service running \`watch\`. Flags: --box-phux PATH, --no-service
  sync    Join each running box that has not joined; forget destroyed ones
  watch   Run \`sync\` every --interval seconds (default 2) until stopped
  remove  Stop the watcher, remove the loadout, forget every box

  --hub HOST:PORT  what boxes dial (default host.min.internal and this server's QUIC port)
  --min PATH       the Minimal CLI (default min on PATH, else ~/.local/bin/min)`;

export function parseArgs(argv: string[]): { verb: string; opts: Opts } {
  const [verb = "", ...rest] = argv;
  const opts: Opts = {};
  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i];
    const value = () => rest[++i] ?? fail(`${flag} needs a value`);
    if (flag === "--hub") opts.hub = value();
    else if (flag === "--min") opts.min = value();
    else if (flag === "--box-phux" && verb === "setup") opts.boxPhux = value();
    else if (flag === "--no-service" && verb === "setup") opts.noService = true;
    else if (flag === "--interval" && verb === "watch") {
      opts.interval = Number(value());
      if (!(opts.interval >= 1 && opts.interval <= 3600))
        fail("--interval is seconds, from 1 to 3600");
    } else fail(`unknown flag ${flag}\n\n${USAGE}`);
  }
  return { verb, opts };
}

async function main(argv: string[]): Promise<number> {
  try {
    const { verb, opts } = parseArgs(argv);
    if (verb === "setup") setup(opts);
    else if (verb === "sync") sync(context(opts), new Memory());
    else if (verb === "watch") await watch(context(opts), opts.interval ?? 2);
    else if (verb === "remove") remove();
    else {
      console.error(USAGE);
      return verb === "help" || verb === "--help" || verb === "-h" ? 0 : 2;
    }
    return 0;
  } catch (error) {
    warn((error as Error).message);
    return 1;
  }
}

if (import.meta.main) process.exit(await main(Bun.argv.slice(2)));
