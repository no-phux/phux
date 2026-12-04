// Open consumer PRs for an immutable private PHUX brand release
// (.github/workflows/brand-update.yml).
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { isTable, list, type Table } from "../lib/value.ts";
import { BrandError, check, digest, encode, field, install, readBundle } from "./brand.ts";

const SOURCE = "no-phux/phux-brand";
const REPOSITORIES = ["phux", "phux-mobile", "website", "ops"];

/** A child that exited non-zero, like subprocess.CalledProcessError. */
export class CommandError extends Error {}

/** Run `args` and return its trimmed stdout; stderr goes to the caller's. */
function run(args: string[], cwd?: string, source = false): string {
  const env = { ...process.env };
  if (source) env["GH_TOKEN"] = env["BRAND_READ_TOKEN"] ?? env["GH_TOKEN"] ?? "";
  const result = Bun.spawnSync(args, {
    env,
    ...(cwd === undefined ? {} : { cwd }),
    stdio: ["inherit", "pipe", "inherit"],
  });
  if (result.exitCode !== 0) {
    throw new CommandError(
      `Command '${args.join(" ")}' returned non-zero exit status ${result.exitCode}.`,
    );
  }
  return result.stdout.toString().trim();
}

export type Api = (endpoint: string) => unknown;

const ghApi: Api = (endpoint) => JSON.parse(run(["gh", "api", endpoint], undefined, true));

export function approvedReleaseTag(value: unknown): string {
  const release = isTable(value) ? value : {};
  if (field(release, "draft") || field(release, "prerelease") || !release["immutable"]) {
    throw new BrandError("brand automation accepts only published immutable stable releases");
  }
  const tag = field(release, "tag_name");
  if (typeof tag !== "string" || !/^v\d+\.\d+\.\d+$/.test(tag)) {
    throw new BrandError("unexpected brand release tag");
  }
  return tag;
}

export function archiveChecksum(value: unknown): string {
  const assets = list(field(value, "assets")).filter(
    (item) => field(item, "name") === "phux-brand.zip",
  );
  const assetDigest = isTable(assets[0]) ? assets[0]["digest"] : undefined;
  if (
    assets.length !== 1 ||
    typeof assetDigest !== "string" ||
    !/^sha256:[0-9a-f]{64}$/.test(assetDigest)
  ) {
    throw new BrandError("release lacks a uniquely checksummed brand archive");
  }
  return assetDigest.split(":")[1] ?? "";
}

export function release(version: string | undefined, api: Api = ghApi): [string, string] {
  if (version && !/^\d+\.\d+\.\d+$/.test(version)) {
    throw new BrandError("version must be a stable semantic version");
  }
  const endpoint = version ? `tags/v${version}` : "latest";
  const value = api(`repos/${SOURCE}/releases/${endpoint}`);
  return [approvedReleaseTag(value), archiveChecksum(value)];
}

function git(root: string, ...args: string[]): string {
  return run(
    ["git", "-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential", ...args],
    root,
  );
}

export function publicKit(
  root: string,
  archive: string,
  checksum: string,
  manifest: Table,
  revision: string,
): void {
  const version = String(field(manifest, "version"));
  const target = join(root, "public/brand/releases", version);
  mkdirSync(target, { recursive: true });
  const existing = join(target, "phux-brand.zip");
  if (existsSync(existing) && digest(readFileSync(existing)) !== checksum) {
    throw new BrandError("refusing to replace an already-published brand version");
  }
  copyFileSync(archive, existing);
  writeFileSync(join(target, "SHA256SUMS"), `${checksum}  phux-brand.zip\n`);
  // The release's own manifest.json: the archive's, plus the revision 2.x leaves out of it.
  writeFileSync(join(target, "manifest.json"), encode({ ...manifest, source_revision: revision }));
  const indexPath = join(root, "public/brand/index.json");
  const index: unknown = existsSync(indexPath)
    ? JSON.parse(readFileSync(indexPath, "utf8"))
    : { schema: 1, releases: {} };
  const releases = field(index, "releases") as Table;
  releases[version] = { sha256: checksum, source_revision: revision };
  writeFileSync(indexPath, encode(index));
}

export function newer(proposed: string, current: string): boolean {
  const left = proposed.split(".").map(Number);
  const right = current.split(".").map(Number);
  for (let index = 0; index < Math.max(left.length, right.length); index++) {
    const a = left[index];
    const b = right[index];
    if (a === undefined) return false;
    if (b === undefined) return true;
    if (a !== b) return a > b;
  }
  return false;
}

function propose(
  directory: string,
  repository: string,
  archive: string,
  checksum: string,
  manifest: Table,
  revision: string,
  rollback: boolean,
): string {
  const root = join(directory, repository);
  git(
    directory,
    "clone",
    "--quiet",
    "--depth",
    "1",
    "--branch",
    "main",
    `https://github.com/no-phux/${repository}.git`,
    root,
  );
  const old = check(root);
  const version = String(field(manifest, "version"));
  if (old.version === version) {
    if (old.sha256 !== checksum)
      throw new BrandError(`${repository}: published version changed checksum`);
    return `${repository}: already pinned to ${version}`;
  }
  if (!rollback && !newer(version, old.version)) {
    return `${repository}: newer release already installed; skipping ${version}`;
  }
  const branch = `chore/brand-v${version}`;
  const repo = `no-phux/${repository}`;
  const existingPrs = list(
    JSON.parse(
      run([
        "gh",
        "pr",
        "list",
        "--repo",
        repo,
        "--head",
        branch,
        "--base",
        "main",
        "--json",
        "url",
      ]),
    ),
  );
  if (existingPrs.length > 0) return String(field(existingPrs[0], "url"));
  git(root, "switch", "-c", branch);
  install(root, archive, checksum);
  check(root);
  if (repository === "website") publicKit(root, archive, checksum, manifest, revision);
  const settings: unknown = JSON.parse(readFileSync(join(root, "brand.config.json"), "utf8"));
  const targets = [
    "brand.lock.json",
    ...Object.values(field(settings, "targets") as Record<string, string>),
  ];
  if (repository === "website") targets.push("public/brand/releases", "public/brand/index.json");
  git(root, "add", "--", ...targets);
  git(
    root,
    "-c",
    "user.name=PHUX Brand Bot",
    "-c",
    "user.email=phux-brand[bot]@users.noreply.github.com",
    "-c",
    "core.hooksPath=/dev/null",
    "commit",
    "-m",
    `chore(brand): update approved assets to ${version}`,
  );
  git(root, "-c", "core.hooksPath=/dev/null", "push", "origin", branch);
  const body = join(directory, `${repository}-body.md`);
  writeFileSync(
    body,
    `Update approved PHUX brand assets from ${old.version} to ${version}.\n\n` +
      `Source revision: \`${revision}\`.\n` +
      `Archive SHA-256: \`${checksum}\`.\n\n` +
      "Verified the complete release manifest and this consumer's committed assets. " +
      "Normal builds require no private repository access. Consumer CI remains the merge gate.\n",
  );
  return run([
    "gh",
    "pr",
    "create",
    "--repo",
    repo,
    "--base",
    "main",
    "--head",
    branch,
    "--title",
    `chore(brand): update assets to ${version}`,
    "--body-file",
    body,
  ]);
}

/** Verify the chosen release and propose it to every consumer repository. */
export function update(version: string | undefined, rollback: boolean): void {
  const [tag, checksum] = release(version);
  const directory = mkdtempSync(join(tmpdir(), "phux-brand-update-"));
  try {
    run(
      [
        "gh",
        "release",
        "download",
        tag,
        "--repo",
        SOURCE,
        "--pattern",
        "phux-brand.zip",
        "--dir",
        directory,
      ],
      undefined,
      true,
    );
    const archive = join(directory, "phux-brand.zip");
    const { manifest } = readBundle(archive, checksum);
    const revision = String(field(ghApi(`repos/${SOURCE}/commits/${tag}`), "sha"));
    // 2.x archives carry no revision, so the same files build the same
    // bytes; the tag names the commit.
    if (
      manifest["version"] !== tag.slice(1) ||
      (manifest["source_revision"] ?? revision) !== revision
    ) {
      throw new BrandError("brand manifest does not match the published release tag");
    }
    const failures: string[] = [];
    for (const repository of REPOSITORIES) {
      try {
        console.log(
          propose(directory, repository, archive, checksum, manifest, revision, rollback),
        );
      } catch (error) {
        failures.push(`${repository}: ${error instanceof Error ? error.message : String(error)}`);
      }
    }
    if (failures.length > 0) throw new Failure(failures.join("\n"));
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}
