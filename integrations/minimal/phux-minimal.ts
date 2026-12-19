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

import { join, resolve } from "node:path";

import { boxBinary, installLoadout, removeLoadout } from "./files.ts";
import { fail, phuxJson, say, stateDir, warn } from "./run.ts";
import { installService, uninstallService } from "./service.ts";
import { Memory, context, forget, loadJoined, saveJoined, sync, watch } from "./sync.ts";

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
  const unit = opts.noService
    ? undefined
    : installService(resolve(import.meta.path), ctx.min, opts.hub);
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
