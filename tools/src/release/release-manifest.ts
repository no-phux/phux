// Build and publish the channel manifests (ADR-0176) from git and GitHub.
//
// `stable` derives channels/stable.json from the newest published releases.
// `next` and `blood` publish a CLI build onto the moving prerelease of that
// name and record it in channels/<name>.json. `lts` points channels/lts.json at one
// promoted stable release that is signed and passed the soak gate.
// Every published manifest gets a `.minisig` from the release key.
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { describe, Failure, required, UsageError, type Command } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { gh, ghLines } from "../lib/github.ts";
import { status } from "../lib/output.ts";
import { capture, ProcessError } from "../lib/process.ts";
import { repoPath } from "../lib/repo.ts";
import { isTable, list, str, table, type Table } from "../lib/value.ts";
import {
  assetName,
  bridgeRecord,
  DESKTOP,
  desktopAssetNames,
  desktopEntry,
  DIGEST,
  entry,
  fixtures,
  manifest,
  now,
  render,
  serverAssetName,
  SHA,
  TARGETS,
  valid,
  VERSION,
  isCommitChannel,
  type Channel,
  type CommitChannel,
} from "./manifest.ts";
import { compareVersions, parseTag, type Version } from "./publish-plan.ts";

const REPO = "no-phux/phux";
/** The commit status soak.yml sets on a commit that passed it. */
export const SOAK_CONTEXT = "soak";
const PROTOCOL_SOURCE =
  /pub const PROTOCOL_VERSION: Version = Version \{\s*major: (\d+),\s*minor: (\d+),/;

// --- git ---------------------------------------------------------------------

const gitHere = (args: string[]): string => git(args, process.cwd()).trim();

/** The commit `tag` names, fetching the tag when this checkout predates it. */
function tagCommit(tag: string): string {
  try {
    return gitHere(["rev-parse", `${tag}^{commit}`]);
  } catch {
    gitHere(["fetch", "--quiet", "--no-tags", "origin", `refs/tags/${tag}:refs/tags/${tag}`]);
    return gitHere(["rev-parse", `${tag}^{commit}`]);
  }
}

const showAt = (ref: string, path: string): string => gitHere(["show", `${ref}:${path}`]);

function protocolAt(ref: string): string {
  const match = PROTOCOL_SOURCE.exec(showAt(ref, "crates/phux-protocol/src/lib.rs"));
  if (match === null) throw new Failure(`PROTOCOL_VERSION not found at ${ref}`);
  return `${Number(match[1])}.${Number(match[2])}`;
}

function versionAt(ref: string): string {
  const cargo = table(Bun.TOML.parse(showAt(ref, "Cargo.toml")));
  const version = table(table(cargo["workspace"])["package"])["version"];
  return valid(VERSION, version, `phux version at ${ref}`);
}

// --- GitHub ------------------------------------------------------------------

const ghRelease = (...args: string[]): string => gh(["release", ...args, "--repo", REPO]);

/** The release named `tag`, or undefined when there is none; any other failure throws. */
function release(tag: string): Table | undefined {
  try {
    return table(JSON.parse(gh(["api", `repos/${REPO}/releases/tags/${tag}`])));
  } catch (error) {
    if (error instanceof ProcessError && error.stderr.includes("HTTP 404")) return undefined;
    throw error;
  }
}

const assetsOf = (release: Table | undefined): Table[] => list(release?.["assets"]).map(table);

/** The SHA-256 GitHub records for the asset `name`. */
export function recordedDigest(assets: readonly unknown[], name: string): string {
  const asset = assets.map(table).find((candidate) => candidate["name"] === name);
  if (asset === undefined) throw new Failure(`${name} is not published`);
  const value = str(asset["digest"]) ?? "";
  if (!value.startsWith("sha256:")) throw new Failure(`${name} has no recorded sha256`);
  return valid(DIGEST, value.slice("sha256:".length), `${name} sha256`);
}

/** `{target: hex}` from the SHA-256 GitHub records for each of a build's assets. */
export function assetDigests(
  assets: readonly unknown[],
  channel: Channel,
  id: string,
): Record<string, string> {
  return Object.fromEntries(
    TARGETS.map((target) => [target, recordedDigest(assets, assetName(channel, id, target))]),
  );
}

/** Create a prerelease that is never Latest, unless it already exists. */
function ensurePrerelease(tag: string, notes: string, target?: string): void {
  if (release(tag) !== undefined) return;
  const args = ["create", tag, "--prerelease", "--latest=false", "--title", tag, "--notes", notes];
  try {
    ghRelease(...args, ...(target ? ["--target", target] : []));
  } catch (error) {
    // release.yml and next.yml can race to create `channels`.
    if (release(tag) === undefined) throw error;
  }
}

/**
 * Upload files written to a scratch directory, then remove it. `signed` adds
 * each file's `.minisig` from the release key (PHUX_MINISIGN_SECRET_KEY), and
 * a missing key fails rather than publishing unsigned.
 */
function uploadFiles(tag: string, files: Record<string, string>, signed = false): void {
  const dir = mkdtempSync(join(tmpdir(), "release-manifest-"));
  try {
    const paths = Object.entries(files).flatMap(([name, text]) => {
      const path = join(dir, name);
      writeFileSync(path, text);
      if (!signed) return [path];
      capture(["bash", repoPath("packaging/sign-release.sh"), path]);
      return [path, `${path}.minisig`];
    });
    ghRelease("upload", tag, ...paths, "--clobber");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** The manifest clients see now, or undefined before the first publish. */
function publishedManifest(channel: Channel): Table | undefined {
  const name = `${channel}.json`;
  if (!assetsOf(release("channels")).some((asset) => asset["name"] === name)) return undefined;
  return table(JSON.parse(ghRelease("download", "channels", "--pattern", name, "--output", "-")));
}

function publishManifest(document: Table, current: Table | undefined): void {
  const name = `${String(document["channel"])}.json`;
  const timeless = (value: Table): Table => ({ ...value, generated_at: null });
  const signed = assetsOf(release("channels")).some((asset) => asset["name"] === `${name}.minisig`);
  if (
    signed &&
    current !== undefined &&
    Bun.deepEquals(timeless(current), timeless(document), true)
  ) {
    console.log(`${name} is already current`);
    return;
  }
  ensurePrerelease(
    "channels",
    "Release manifests, one per channel, each signed (.minisig). Not a release.",
  );
  uploadFiles("channels", { [name]: render(document) }, true);
  console.log(`published ${name}`);
}

// --- stable ------------------------------------------------------------------

/** The newest published CLI release row. */
export function newestStable(rows: Iterable<unknown>): Table | undefined {
  let newest: { version: Version; row: Table } | undefined;
  for (const value of rows) {
    const row = table(value);
    const identity = parseTag(str(row["tag_name"]) ?? "");
    if (row["draft"] || row["prerelease"] || identity?.component !== "phux") continue;
    if (newest === undefined || compareVersions(identity.version, newest.version) > 0) {
      newest = { version: identity.version, row };
    }
  }
  return newest?.row;
}

function stableEntry(row: Table): Table {
  const tag = str(row["tag_name"]) ?? "";
  const version = parseTag(tag)?.version.join(".") ?? "";
  const sha = tagCommit(tag);
  const digests = assetDigests(list(row["assets"]), "stable", version);
  return entry("stable", version, sha, protocolAt(sha), digests);
}

function stable(out: string, publish: boolean): number {
  const listing = ghLines([
    "api",
    "--paginate",
    `repos/${REPO}/releases?per_page=100`,
    "--jq",
    ".[] | {tag_name, draft, prerelease, assets: [.assets[] | {name, digest}]}",
  ]);
  const current = publishedManifest("stable");
  const row = newestStable(listing);
  if (row === undefined) throw new Failure("nothing is published on stable");
  let phux: Table;
  let failed = false;
  try {
    phux = stableEntry(row);
  } catch (error) {
    // Keep what clients see now; the red job says the lane needs a look.
    status("error", `stable phux: ${describe(error)}`);
    const previous = manifestEntry(current);
    if (!isTable(previous) || Object.keys(previous).length === 0) {
      throw new Failure("nothing is published on stable");
    }
    phux = previous;
    failed = true;
  }
  const document = manifest("stable", phux, now());
  writeFileSync(out, render(document));
  console.log(`wrote ${out}`);
  if (publish) publishManifest(document, current);
  return failed ? 1 : 0;
}

// --- lts ---------------------------------------------------------------------

/**
 * Why the release `row` for `tag` cannot be promoted to lts: it must be a
 * published CLI release carrying every target's tarball, checksum and
 * signature. Undefined when it can.
 */
export function ltsRefusal(tag: string, row: Table | undefined): string | undefined {
  const identity = parseTag(tag);
  if (identity?.component !== "phux") return `${tag} is not a CLI release tag (vX.Y.Z)`;
  if (row === undefined) return `${tag} has no release`;
  if (row["draft"] || row["prerelease"]) return `${tag} is not a published stable release`;
  const names = new Set(assetsOf(row).map((asset) => asset["name"]));
  const version = identity.version.join(".");
  for (const target of TARGETS) {
    const name = assetName("lts", version, target);
    for (const file of [name, `${name}.sha256`, `${name}.sha256.minisig`]) {
      if (!names.has(file)) return `${tag} is missing ${file}`;
    }
  }
  return undefined;
}

/** Whether the newest `soak` status among a commit's statuses (newest first) passed. */
export function soakPassed(statuses: readonly unknown[]): boolean {
  const newest = statuses.map(table).find((status) => status["context"] === SOAK_CONTEXT);
  return newest?.["state"] === "success";
}

function lts(tag: string, out: string, publish: boolean): number {
  const row = release(tag);
  const refusal = ltsRefusal(tag, row);
  if (refusal !== undefined || row === undefined)
    throw new Failure(refusal ?? `${tag} has no release`);
  const sha = tagCommit(tag);
  const statuses = ghLines([
    "api",
    "--paginate",
    `repos/${REPO}/commits/${sha}/statuses?per_page=100`,
    "--jq",
    ".[] | {context, state}",
  ]);
  if (!soakPassed(statuses)) {
    throw new Failure(
      `${tag} (${sha}) has no passing ${SOAK_CONTEXT} status; run soak.yml with ref ${tag} first`,
    );
  }
  const version = parseTag(tag)?.version.join(".") ?? "";
  const digests = assetDigests(list(row["assets"]), "lts", version);
  const phux = entry("lts", version, sha, protocolAt(sha), digests);
  const document = manifest("lts", phux, now());
  writeFileSync(out, render(document));
  console.log(`wrote ${out}`);
  if (publish) publishManifest(document, publishedManifest("lts"));
  return 0;
}

// --- next and blood ----------------------------------------------------------

/**
 * The digest of the built asset `name`, whose sidecar matches it and
 * carries a signature (ADR-0178).
 */
export function verifiedAsset(dist: string, name: string): string {
  const path = join(dist, name);
  if (!existsSync(path)) throw new Failure(`${name} was not built`);
  const digest = new Bun.CryptoHasher("sha256").update(readFileSync(path)).digest("hex");
  const sidecar = readFileSync(`${path}.sha256`, "utf8").trim().split(/\s+/);
  if (sidecar.length !== 2 || sidecar[0] !== digest || sidecar[1] !== name) {
    throw new Failure(`${name}.sha256 does not match ${name}`);
  }
  const signature = `${path}.sha256.minisig`;
  if (!existsSync(signature) || !statSync(signature).isFile()) {
    throw new Failure(`${name}.sha256 is not signed`);
  }
  return digest;
}

/** `{target: digest}` for each built CLI asset, verified as {@link verifiedAsset} does. */
export function verifiedDist(
  channel: CommitChannel,
  sha: string,
  dist: string,
): Record<string, string> {
  return Object.fromEntries(
    TARGETS.map((target) => [target, verifiedAsset(dist, assetName(channel, sha, target))]),
  );
}

/** Each of the desktop app's assets with its digest. */
export function verifiedDesktop(
  channel: CommitChannel,
  sha: string,
  dist: string,
): Record<string, string> {
  return Object.fromEntries(
    desktopAssetNames(channel, sha).map((name) => [name, verifiedAsset(dist, name)]),
  );
}

/** The prefixes of the assets that one publish of a channel replaces: the CLI's, or the desktop app's. */
const CLI_FAMILIES = ["phux-", "phux-server-"];
const DESKTOP_FAMILIES = ["phux-desktop-"];

/** The assets of `channel` among `names`, of `families`, that belong to no commit in `keep`. */
export function staleAssets(
  channel: CommitChannel,
  names: readonly string[],
  keep: readonly string[],
  families: readonly string[] = CLI_FAMILIES,
): string[] {
  const prefixes = families.map((family) => `${family}${channel}.`);
  return names.filter((name) => {
    const family = prefixes.find((prefix) => name.startsWith(prefix));
    return family !== undefined && !keep.some((sha) => name.startsWith(`${family}${sha}-`));
  });
}

/**
 * Drop a channel's assets except the commits in `keep`, so a client still
 * downloading the previous build does not 404.
 */
function prune(
  channel: CommitChannel,
  keep: readonly string[],
  families: readonly string[] = CLI_FAMILIES,
): void {
  const names = assetsOf(release(channel)).map((asset) => str(asset["name"]) ?? "");
  for (const name of staleAssets(channel, names, keep, families)) {
    ghRelease("delete-asset", channel, name, "--yes");
    console.log(`pruned ${name}`);
  }
}

function manifestEntry(document: Table | undefined, product = "phux"): unknown {
  return table(document?.["products"])[product];
}

const entrySha = (document: Table | undefined, product = "phux"): string =>
  str(table(manifestEntry(document, product))["sha"]) ?? "";

/** What a CLI publish leaves as it is in the manifest: the entry of the desktop app, if there is one. */
export function desktopOf(document: Table | undefined): Table | undefined {
  const found = manifestEntry(document, DESKTOP);
  if (found === undefined) return undefined;
  return desktopEntry(str(table(found)["version"]) ?? "", str(table(found)["sha"]) ?? "");
}

/** The commit `channel` publishes now, of the CLI or of `product`, or "" before its first build. */
export const publishedSha = (channel: CommitChannel, product = "phux"): string =>
  entrySha(publishedManifest(channel), product);

const NOTES: Record<CommitChannel, string> = {
  next: "Moving next channel (green main). Not a stable release.",
  blood: "Moving blood channel (green BLOOD: phux on the Blood engine). Not a stable release.",
};

/** Upload the assets of `dist` with their signed checksums, and check what arrived. */
function uploadBuilt(channel: CommitChannel, dist: string, built: Record<string, string>): Table[] {
  const paths = Object.keys(built).map((name) => join(dist, name));
  const files = paths.flatMap((path) => [path, `${path}.sha256`, `${path}.sha256.minisig`]);
  ghRelease("upload", channel, ...files, "--clobber");
  const uploaded = assetsOf(release(channel));
  if (Object.entries(built).some(([name, digest]) => recordedDigest(uploaded, name) !== digest)) {
    throw new Failure("the uploaded bytes do not match the build");
  }
  return uploaded;
}

/** Fails where `sha` does not come after `previous`: an app never goes back. */
export function refuseOlder(previous: string, sha: string, cwd = process.cwd()): void {
  if (previous === "" || previous === sha) return;
  if (git(["merge-base", previous, sha], cwd).trim() !== previous) {
    throw new Failure(`the published app of ${previous} is not older than ${sha}`);
  }
}

/**
 * Publish the desktop app built at `sha` beside the CLI that the blood channel has now. Runs after
 * the CLI's publish and never at the same time: both write the manifest.
 */
function publishDesktop(sha: string, dist: string): void {
  valid(SHA, sha, "sha");
  const channel = "blood";
  const built = verifiedDesktop(channel, sha, dist);
  const current = publishedManifest(channel);
  const phux = manifestEntry(current);
  if (!isTable(phux)) throw new Failure("the blood channel has no CLI yet");
  const previous = entrySha(current, DESKTOP);
  refuseOlder(previous, sha);
  const version = versionAt(sha);
  uploadBuilt(channel, dist, built);
  publishManifest(manifest(channel, phux, now(), desktopEntry(version, sha)), current);
  prune(channel, [sha, previous || sha], DESKTOP_FAMILIES);
  console.log(`published Phux Blood ${version} at ${sha} on ${channel}`);
}

/**
 * Publish the CLI built at `sha` to `channel`. The desktop app there stays the one it was, or is taken
 * back: then nobody gets it any more, and whoever has it keeps it.
 */
function publishCommit(
  channel: CommitChannel,
  sha: string,
  dist: string,
  app: "keep" | "take-back",
): void {
  valid(SHA, sha, "sha");
  const built = verifiedDist(channel, sha, dist);
  // macOS installs run the server from this signed bundle; never publish without it.
  const server = serverAssetName(channel, sha);
  const builtServer = verifiedAsset(dist, server);
  const [version, protocol] = [versionAt(sha), protocolAt(sha)];
  const current = publishedManifest(channel);

  ensurePrerelease(channel, NOTES[channel], sha);
  const names = TARGETS.map((target) => [assetName(channel, sha, target), built[target] ?? ""]);
  const all = Object.fromEntries([...names, [server, builtServer]]) as Record<string, string>;
  const digests = assetDigests(uploadBuilt(channel, dist, all), channel, sha);

  const phux = entry(channel, version, sha, protocol, digests);
  const desktop = app === "keep" ? desktopOf(current) : undefined;
  publishManifest(manifest(channel, phux, now(), desktop), current);
  if (channel === "next") {
    const [name, text] = bridgeRecord(sha, version);
    uploadFiles(channel, { [name]: text });
  }

  const previous = entrySha(current);
  if (previous) prune(channel, [sha, previous]);
  console.log(`published phux ${version} at ${sha} on ${channel}`);
}

// --- CLI ---------------------------------------------------------------------

export const releaseManifest: Command = {
  summary: "Build or publish the channel manifests, or check their fixtures.",
  usage: "stable|next|blood|blood-desktop|lts|fixtures [args]",
  help: `  stable --out PATH [--publish]            build stable.json from the published releases
  lts --tag vX.Y.Z --out PATH [--publish]  point lts.json at a signed, soaked stable release
  next|blood --sha SHA --dist DIR          publish the CLI built at SHA to that channel;
                                           with --no-desktop the channel has no Phux Blood after it
  blood-desktop --sha SHA --dist DIR       publish Phux Blood built at SHA to the blood channel
  fixtures [--check]                       rewrite or check the golden fixtures`,
  run(args) {
    const flag = { type: "string" } as const;
    const options = { out: flag, sha: flag, dist: flag, tag: flag };
    const switches = {
      publish: { type: "boolean" },
      check: { type: "boolean" },
      "no-desktop": { type: "boolean" },
    } as const;
    const { values, positionals } = parseArgs({
      args,
      options: { ...options, ...switches },
      allowPositionals: true,
    });
    const [command, ...rest] = positionals;
    if (rest.length > 0) throw new UsageError("too many arguments");
    if (isCommitChannel(command)) {
      const app = values["no-desktop"] === true ? "take-back" : "keep";
      publishCommit(command, required(values.sha, "--sha"), required(values.dist, "--dist"), app);
      return 0;
    }
    switch (command) {
      case "blood-desktop":
        publishDesktop(required(values.sha, "--sha"), required(values.dist, "--dist"));
        return 0;
      case "stable":
        return stable(required(values.out, "--out"), values.publish === true);
      case "lts":
        return lts(
          required(values.tag, "--tag"),
          required(values.out, "--out"),
          values.publish === true,
        );
      case "fixtures":
        return fixtures(values.check === true);
      default:
        throw new UsageError(`unknown command ${String(command)}`);
    }
  },
};
