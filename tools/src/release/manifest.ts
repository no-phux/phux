// The channel manifest document (ADR-0176): names, entries, rendering and the
// golden fixtures every client tests. No git or GitHub here.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { isTable, str, table, type Table } from "../lib/value.ts";

const DOWNLOAD = "https://github.com/no-phux/phux/releases/download";
// `lts` names an explicitly promoted stable release (release-manifest lts).
export const CHANNELS = ["stable", "next", "lts"] as const;
export type Channel = (typeof CHANNELS)[number];
/** The channels that publish commits of a branch, each to a moving prerelease of its own name. What blood has is the
 * last of it, and stays: whoever has an older phux of that name comes to next through it. */
export const COMMIT_CHANNELS = ["next"] as const satisfies readonly Channel[];
export type CommitChannel = (typeof COMMIT_CHANNELS)[number];
export const isCommitChannel = (channel: string | undefined): channel is CommitChannel =>
  COMMIT_CHANNELS.some((known) => known === channel);
/** CLI releases remain Unix-only; Windows runs that CLI inside WSL. */
export const TARGETS = [
  "aarch64-apple-darwin",
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-gnu",
] as const;
const FIXTURES = "packaging/release-manifest";

// The POSIX installers parse the rendered file with awk, so values stay in
// this alphabet and the document has no arrays.
const SAFE = /^[A-Za-z0-9._:/+-]*$/;
const KEY = /^[A-Za-z0-9_-]+$/;
export const VERSION = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/;
export const SHA = /^[0-9a-f]{40}$/;
export const DIGEST = /^[0-9a-f]{64}$/;
export const PROTOCOL = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/;

export function valid(pattern: RegExp, value: unknown, what: string): string {
  if (typeof value !== "string" || !pattern.test(value)) {
    throw new Failure(`${what} is not valid: ${JSON.stringify(value) ?? String(value)}`);
  }
  return value;
}

/** The naming rule every client derives on its own (ADR-0176 decision 1). */
export function assetName(channel: Channel, id: string, target: string): string {
  return `phux-${isCommitChannel(channel) ? `${channel}.` : "v"}${id}-${target}.tar.gz`;
}

/** Of a channel's moving prerelease. */
export const NOTES: Record<CommitChannel, string> = {
  next: "Moving next channel (green main, published with each push). Not a stable release.",
};

/** For a channel's notes: which run compiled the phux of `sha`. The one that signs it may be another. */
export function origin(sha: string, run: string): string {
  valid(/^\d+$/, run, "--built-by");
  return `phux ${sha} was built by https://github.com/no-phux/phux/actions/runs/${run}`;
}

/** The one target `phux Server.app` is built for. */
const SERVER_TARGET = "aarch64-apple-darwin";

/**
 * `phux Server.app`'s archive beside the CLI's (docs/install.md#macos-permissions).
 * No manifest names it: the installer and `phux update` derive it.
 */
export function serverAssetName(channel: Channel, id: string): string {
  return assetName(channel, id, SERVER_TARGET).replace("phux-", "phux-server-");
}

/**
 * The desktop app in Blood: an archive for each target, which the installer and `phux update` take, and
 * a disk image to download. Only a notarized Mac app gets an image. The manifest names only its version
 * and commit: {@link desktopEntry}. `id` is as for {@link assetName}.
 */
export function desktopAssetNames(channel: Channel, id: string): string[] {
  const names = TARGETS.map((target) =>
    assetName(channel, id, target).replace("phux-", "phux-desktop-"),
  );
  const image = assetName(channel, id, SERVER_TARGET).replace(/\.tar\.gz$/, ".dmg");
  return [...names, image.replace("phux-", "phux-desktop-")];
}

/** The product of the desktop app in a manifest. */
export const DESKTOP = "phux-blood";

/**
 * The newest published desktop app. A numbered release has it at the CLI's own version and commit. On
 * next it has a commit of its own, as it is built only when it changed and comes after the CLI.
 * Its archives' signed checksums are beside them. Older clients and installers ignore this product.
 */
export function desktopEntry(version: string, sha: string): Table {
  return {
    version: valid(VERSION, version, "app version"),
    sha: valid(SHA, sha, "app sha"),
  };
}

export function manifestEntry(document: Table | undefined, product = "phux"): unknown {
  return table(document?.["products"])[product];
}

export const entrySha = (document: Table | undefined, product = "phux"): string =>
  str(table(manifestEntry(document, product))["sha"]) ?? "";

/** What a CLI publish leaves as it is in the manifest: the entry of the desktop app, if there is one. */
export function desktopOf(document: Table | undefined): Table | undefined {
  const found = manifestEntry(document, DESKTOP);
  if (found === undefined) return undefined;
  return desktopEntry(str(table(found)["version"]) ?? "", str(table(found)["sha"]) ?? "");
}

/**
 * The CLI release entry. `release`, `name` and `url` are derived, and current
 * clients ignore them; v0.87.0 checks them (ADR-0176 decision 8).
 */
export function entry(
  channel: Channel,
  version: string,
  sha: string,
  protocol: string,
  digests: Record<string, string>,
): Table {
  const given = Object.keys(digests);
  if (given.length !== TARGETS.length || !TARGETS.every((target) => target in digests)) {
    throw new Failure(`phux needs digests for exactly ${TARGETS.join(", ")}`);
  }
  const [release, id] = isCommitChannel(channel) ? [channel, sha] : [`v${version}`, version];
  const artifacts: Table = {};
  for (const target of TARGETS) {
    const name = assetName(channel, id, target);
    const sha256 = valid(DIGEST, digests[target], `${name} sha256`);
    artifacts[target] = { name, url: `${DOWNLOAD}/${release}/${name}`, sha256 };
  }
  return {
    version: valid(VERSION, version, "phux version"),
    release,
    sha: valid(SHA, sha, "phux sha"),
    protocol: valid(PROTOCOL, protocol, "phux protocol"),
    artifacts,
  };
}

export function manifest(
  channel: Channel,
  phux: Table,
  generatedAt: string,
  desktop?: Table,
): Table {
  // Retired desktop clients interpret the absent entry as "no update". Rune has its own feed.
  const products = desktop === undefined ? { phux } : { phux, [DESKTOP]: desktop };
  return { schema_version: 1, channel, generated_at: generatedAt, products };
}

function checkRenderable(value: unknown, path: string): void {
  if (typeof value === "string") {
    valid(SAFE, value, path);
  } else if (isTable(value)) {
    if (Object.keys(value).length === 0) throw new Failure(`${path} is an empty object`);
    for (const [key, child] of Object.entries(value)) {
      valid(KEY, key, `key at ${path}`);
      checkRenderable(child, `${path}.${key}`);
    }
  } else if (!Number.isInteger(value)) {
    throw new Failure(`${path} has unsupported value ${JSON.stringify(value)}`);
  }
}

export function render(document: Table): string {
  checkRenderable(document, "manifest");
  return `${JSON.stringify(document, null, 2)}\n`;
}

export function now(): string {
  return new Date().toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** The pre-manifest next pointer an older binary reads (ADR-0176 decision 8). */
export function bridgeRecord(sha: string, version: string): [string, string] {
  const record: Table = {
    schema_version: 1,
    channel: "next",
    product: "phux",
    sha,
    version,
  };
  record["published_at"] = now();
  return ["channel.json", `${JSON.stringify(record, null, 2)}\n`];
}

/** Placeholder single-hex-digit digests, wrapping after f. */
function fakeDigests(first: number): Record<string, string> {
  return Object.fromEntries(
    TARGETS.map((target, index) => [target, ((index + first) % 16).toString(16).repeat(64)]),
  );
}

/** On a channel of commits the app is older than the CLI; a numbered release has both. */
const fixtureApp = (channel: Channel): Table =>
  isCommitChannel(channel)
    ? desktopEntry("9.8.6", "b".repeat(40))
    : desktopEntry("9.8.7", "a".repeat(40));

export function fixture(channel: Channel): Table {
  return manifest(
    channel,
    entry(channel, "9.8.7", "a".repeat(40), "0.9", fakeDigests(1)),
    "2026-01-01T00:00:00Z",
    fixtureApp(channel),
  );
}

/** Rewrite the golden fixtures, or with `check` fail when one is stale. */
export function fixtures(check: boolean, root = ROOT): number {
  const stale: string[] = [];
  for (const channel of CHANNELS) {
    const relative = `${FIXTURES}/${channel}.json`;
    const path = join(root, relative);
    const text = render(fixture(channel));
    if (!check) writeFileSync(path, text);
    else if (!existsSync(path) || readFileSync(path, "utf8") !== text) stale.push(relative);
  }
  if (stale.length > 0) {
    throw new Failure(
      `stale: ${stale.join(", ")}; run bun tools/main.ts release-manifest fixtures`,
    );
  }
  return 0;
}
