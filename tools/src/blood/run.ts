// Runs the probes on one client, a few at a time, each on a server of its own.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import type { Probe } from "./probe.ts";
import { APPROVALS } from "./probes-approvals.ts";
import { CONFIG } from "./probes-config.ts";
import { CREDENTIALS } from "./probes-credentials.ts";
import { ABOUT } from "./probes-about.ts";
import { FORK } from "./probes-fork.ts";
import { GO } from "./probes-go.ts";
import { MANAGE } from "./probes-manage.ts";
import { MORE } from "./probes-more.ts";
import { NOTICES } from "./probes-notices.ts";
import { PANES } from "./probes-panes.ts";
import { PLACES } from "./probes-places.ts";
import { PROJECTS } from "./probes-projects.ts";
import { SETTINGS } from "./probes-settings.ts";
import { SIDE } from "./probes-side.ts";
import { TERMINAL } from "./probes-terminal.ts";
import { WEEKLY } from "./probes-weekly.ts";
import { Client, Missed, Server, until } from "./rig.ts";

export const PROBES: Record<string, Probe> = {
  ...TERMINAL,
  ...PANES,
  ...GO,
  ...SIDE,
  ...MANAGE,
  ...PLACES,
  ...ABOUT,
  ...FORK,
  ...APPROVALS,
  ...NOTICES,
  ...MORE,
  ...CREDENTIALS,
  ...PROJECTS,
  ...SETTINGS,
  ...CONFIG,
  ...WEEKLY,
};

/** Why each probe failed, or null for one that passed. */
export type Results = Record<string, string | null>;

interface Subject {
  readonly phux: string;
  readonly blood: string | undefined;
}

async function drive(
  subject: Subject,
  glass: Server,
  folder: string,
  name: string,
): Promise<string | null> {
  const probe = PROBES[name];
  if (probe === undefined) return "no such probe";
  let server: Server | undefined;
  let client: Client | undefined;
  try {
    // One each, because a client lists every session there is.
    server = await Server.start(subject.phux, join(folder, name), probe.server);
    const seed = probe.seed === undefined ? [] : ["/bin/sh", "-c", probe.seed];
    await server.create("work", seed);
    const { config } = probe;
    client = await Client.attach(server, glass, name, "work", { blood: subject.blood, config });
    await probe.run(client);
    return null;
  } catch (error) {
    const why = error instanceof Missed ? error.message : Bun.inspect(error);
    const end = client?.end();
    return end === undefined ? why : `the client had ended with status ${end.status}\n${why}`;
  } finally {
    await server?.stop();
  }
}

/**
 * A phux built without `blood-tui` ignores the client it is given and attaches
 * with its own UI, which passes everything. A client that is not there tells
 * the two apart, and must be refused without harm to the terminal.
 */
async function handsOver(phux: string, glass: Server, folder: string): Promise<void> {
  const server = await Server.start(phux, join(folder, "hands-over"));
  try {
    await server.create("work");
    const blood = join(folder, "no-such-client");
    const client = await Client.attach(server, glass, "hands-over", "work", { blood });
    const end = await until(
      () => client.end() ?? (client.wrote().includes("\x1b[?1049h") || undefined),
      "a refusal",
    );
    const screen = (await client.screen()).replaceAll("\n", "");
    if (end === true || !screen.includes("no-such-client")) {
      throw new Failure(
        `${phux} does not attach with the Blood client; build it with --features blood-tui`,
      );
    }
    if (end.status !== 1 || !end.cooked)
      throw new Failure(`a missing client ended badly: ${screen}`);
  } finally {
    await server.stop();
  }
}

export async function runProbes(
  subject: Subject,
  names: readonly string[],
  jobs: number,
): Promise<Results> {
  const folder = mkdtempSync(join(tmpdir(), "bp-"));
  const results: Results = {};
  const queue = [...names];
  const glass = await Server.start(subject.phux, join(folder, "glass"));
  const worker = async (): Promise<void> => {
    for (let name = queue.shift(); name !== undefined; name = queue.shift()) {
      const started = Date.now();
      const why = await drive(subject, glass, folder, name);
      results[name] = why;
      const took = ((Date.now() - started) / 1000).toFixed(1);
      console.log(`${why === null ? "pass" : "FAIL"} ${name} (${took} s)`);
    }
  };
  try {
    if (subject.blood !== undefined) await handsOver(subject.phux, glass, folder);
    await Promise.all(Array.from({ length: jobs }, worker));
  } finally {
    await glass.stop();
    rmSync(folder, { recursive: true, force: true });
  }
  return results;
}
