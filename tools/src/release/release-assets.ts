// Whether the files of a release are all there, and their digests: as built, and as GitHub has them.
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { str, table } from "../lib/value.ts";
import { assetName, desktopAssetNames, DIGEST, TARGETS, valid, type Channel } from "./manifest.ts";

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

/**
 * Whether the release of `version` has the desktop app. Releases of phux 1.x have none; one with only
 * some of it is broken.
 */
export function hasDesktop(assets: readonly unknown[], version: string): boolean {
  const names = new Set(assets.map((asset) => table(asset)["name"]));
  const wanted = desktopAssetNames("stable", version).flatMap((name) => [
    name,
    `${name}.sha256`,
    `${name}.sha256.minisig`,
  ]);
  const missing = wanted.filter((name) => !names.has(name));
  if (missing.length === wanted.length) return false;
  if (missing.length > 0) throw new Failure(`v${version} is missing ${missing.join(", ")}`);
  return true;
}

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
