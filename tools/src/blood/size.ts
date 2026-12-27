// Holds a packed archive against the one that people have of the same channel and system.
import { statSync } from "node:fs";
import { basename } from "node:path";
import { describe, Failure } from "../lib/command.ts";
import { list, str, table } from "../lib/value.ts";

const RELEASES = "https://api.github.com/repos/no-phux/phux/releases/tags/";
/** How much larger one build may be than the one before. A 2.0 server beside the 1.x one costs most of it. */
export const MOST = 1.15;
const mib = (bytes: number): string => (bytes / 2 ** 20).toFixed(1);

/** The newest whole archive like `archive` in the release, of another commit. */
export function published(release: unknown, archive: string): { name: string; size: number } {
  const like = /^(phux-[a-z]+\.)[0-9a-f]{40}(-.+)$/.exec(archive);
  if (like === null) throw new Failure(`${archive} is not named by its commit`);
  const [, before = "", after = ""] = like;
  const found = list(table(release)["assets"])
    .map(table)
    // Another run may be putting one there now.
    .filter((it) => it["state"] === "uploaded")
    .map((it) => ({
      name: str(it["name"]) ?? "",
      size: Number(it["size"]),
      at: str(it["created_at"]) ?? "",
    }))
    .filter(({ name }) => name !== archive && name.startsWith(before) && name.endsWith(after))
    .filter(({ name }) => name.length === archive.length)
    .sort((a, b) => b.at.localeCompare(a.at))[0];
  if (found === undefined) {
    throw new Failure(`the channel has no other archive like ${archive}`);
  }
  return found;
}

export function compared(size: number, before: { name: string; size: number }): string {
  const share = size / before.size;
  const by = `${((share - 1) * 100).toFixed(1)} %`;
  const said = `${mib(size)} MiB, ${by} against the ${mib(before.size)} of ${before.name}`;
  if (share > MOST) throw new Failure(`the archive is too large: ${said}`);
  return said;
}

/** Seconds before GitHub is asked again. A Mac's build of 25 minutes is lost when it does not answer. */
const PAUSES = [5, 15, 40];
type Ask = (url: string) => Promise<Response>;

/** What URL answers, asked again while the network or GitHub itself fails. Any other refusal is final. */
export async function asked(
  url: string,
  ask: Ask,
  sleep: (ms: number) => Promise<void> = Bun.sleep,
): Promise<unknown> {
  for (let tries = 0; ; tries++) {
    let why: string;
    try {
      const answer = await ask(url);
      if (answer.ok) return await answer.json();
      why = `GitHub answers ${String(answer.status)} for ${url}`;
      if (answer.status < 500 && answer.status !== 429) throw new Failure(why);
    } catch (error) {
      if (error instanceof Failure) throw error;
      why = describe(error);
    }
    const pause = PAUSES[tries];
    if (pause === undefined) throw new Failure(why);
    console.error(`${why}; asked again in ${String(pause)} s`);
    await sleep(pause * 1000);
  }
}

export async function sizeCheck(archive: string, token: string | undefined): Promise<string> {
  const name = basename(archive);
  const channel = /^phux-([a-z]+)\./.exec(name)?.[1] ?? "";
  const headers: Record<string, string> =
    token === undefined || token === "" ? {} : { Authorization: `Bearer ${token}` };
  const release = await asked(`${RELEASES}${channel}`, (url) =>
    fetch(url, { headers, signal: AbortSignal.timeout(30_000) }),
  );
  return compared(statSync(archive).size, published(release, name));
}
