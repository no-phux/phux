// Install and verify PHUX brand releases: the consumer side of phux-brand.
// `brand.config.json` maps release assets to repository paths and
// `brand.lock.json` pins the installed release; nothing here needs the
// private source repository or, except `restore`, the network.
import { createHash, randomBytes } from "node:crypto";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve, sep } from "node:path";
import { Failure } from "../lib/command.ts";
import { isTable, table, type Table } from "../lib/value.ts";
import { isDir, isSymlink, ZipArchive } from "./zip.ts";

export const MAX_BYTES = 100 * 1024 * 1024;
export const PUBLIC_BASE = "https://phux.sh/brand/releases";
const CONSUMERS = ["phux", "mobile", "website", "ops"];
const VERSION = /^\d+\.\d+\.\d+$/;

/** A rejected bundle, configuration or lock (brand.py's ValueError family). */
export class BrandError extends Failure {}

export function digest(data: Uint8Array): string {
  return createHash("sha256").update(data).digest("hex");
}

/** Compare by code point, as Python orders str keys. */
function byCodePoint(left: string, right: string): number {
  const a = Array.from(left, (char) => char.codePointAt(0) ?? 0);
  const b = Array.from(right, (char) => char.codePointAt(0) ?? 0);
  for (let index = 0; index < Math.min(a.length, b.length); index++) {
    const diff = (a[index] ?? 0) - (b[index] ?? 0);
    if (diff !== 0) return diff;
  }
  return a.length - b.length;
}

/** Python's json.dumps(value, indent=2, sort_keys=True) (ASCII-only output). */
function dumps(value: unknown, depth: number): string {
  if (typeof value === "string") {
    return JSON.stringify(value).replaceAll(
      /[\u007f-￿]/g,
      (char) => `\\u${(char.codePointAt(0) ?? 0).toString(16).padStart(4, "0")}`,
    );
  }
  if (value === null || typeof value !== "object") return JSON.stringify(value) ?? "null";
  const inner = "  ".repeat(depth + 1);
  const items = Array.isArray(value)
    ? value.map((item) => dumps(item, depth + 1))
    : Object.keys(value)
        .toSorted(byCodePoint)
        .map((key) => `${dumps(key, 0)}: ${dumps((value as Table)[key], depth + 1)}`);
  const [open, close] = Array.isArray(value) ? ["[", "]"] : ["{", "}"];
  if (items.length === 0) return `${open}${close}`;
  return `${open}\n${items.map((item) => inner + item).join(",\n")}\n${"  ".repeat(depth)}${close}`;
}

export function encode(value: unknown): Uint8Array {
  return new TextEncoder().encode(`${dumps(value, 0)}\n`);
}

/** A required key, failing like Python's KeyError would. */
export function field(value: unknown, key: string): unknown {
  if (!isTable(value) || !(key in value)) throw new BrandError(`'${key}'`);
  return value[key];
}

function readJson(path: string): unknown {
  return JSON.parse(readFileSync(path, "utf8"));
}

function hasControlOrBackslash(name: string): boolean {
  return Array.from(name).some((char) => char === "\\" || (char.codePointAt(0) ?? 0) < 0x20);
}

/** PurePosixPath(name)'s parts after brand.py's safety checks. */
export function safeName(name: unknown): string[] {
  if (typeof name !== "string" || name === "") throw new BrandError("invalid asset path");
  const parts = name.split("/").filter((part) => part !== "" && part !== ".");
  if (name.startsWith("/") || parts.includes("..") || name === ".") {
    throw new BrandError(`unsafe asset path: ${name}`);
  }
  if ((parts.join("/") || ".") !== name || hasControlOrBackslash(name)) {
    throw new BrandError(`noncanonical asset path: ${name}`);
  }
  return parts;
}

function isLink(path: string): boolean {
  try {
    return lstatSync(path).isSymbolicLink();
  } catch {
    return false;
  }
}

/** Path.resolve(strict=False): the existing prefix through realpath, the rest as written. */
function resolveLoose(path: string): string {
  let head = resolve(path);
  const tail: string[] = [];
  for (;;) {
    try {
      return join(realpathSync(head), ...tail);
    } catch {
      const parent = dirname(head);
      if (parent === head) return resolve(path);
      tail.unshift(head.slice(parent.length).replace(/^\//, ""));
      head = parent;
    }
  }
}

function destination(root: string, name: unknown): string {
  const path = join(root, ...safeName(name));
  const ancestors: string[] = [];
  for (let at = dirname(path); ; at = dirname(at)) {
    if (at !== dirname(root)) ancestors.push(at);
    if (dirname(at) === at) break;
  }
  if (isLink(path) || ancestors.some(isLink)) {
    throw new BrandError(`symlink in asset destination: ${String(name)}`);
  }
  const resolved = resolveLoose(path);
  if (resolved !== root && !resolved.startsWith(root === sep ? root : `${root}${sep}`)) {
    throw new BrandError(`asset destination escapes repository: ${String(name)}`);
  }
  return path;
}

function assetDestination(root: string, name: unknown): string {
  const first = safeName(name)[0];
  if ([".git", ".beads", "brand.lock.json", "brand.config.json"].includes(first ?? "")) {
    throw new BrandError(`reserved consumer destination: ${String(name)}`);
  }
  return destination(root, name);
}

export interface Settings {
  consumer: string;
  targets: Record<string, string>;
}

export function config(root: string): Settings {
  const value = readJson(join(root, "brand.config.json"));
  const table = isTable(value) ? value : {};
  if (table["schema"] !== 1 || !CONSUMERS.includes(String(table["consumer"]))) {
    throw new BrandError("unsupported consumer configuration");
  }
  const targets = field(table, "targets");
  const entries = isTable(targets) ? Object.entries(targets) : [];
  if (
    entries.length === 0 ||
    new Set(entries.map(([, target]) => target)).size !== entries.length
  ) {
    throw new BrandError("empty or duplicate consumer destinations");
  }
  for (const [name, target] of entries) {
    safeName(name);
    assetDestination(root, target);
  }
  return { consumer: String(table["consumer"]), targets: targets as Record<string, string> };
}

function archiveNames(archive: ZipArchive): string[] {
  const names = archive.entries.map((entry) => entry.filename);
  if (names.length !== new Set(names).size || names.length > 4096) {
    throw new BrandError("duplicate entries or too many brand files");
  }
  if (archive.entries.reduce((sum, entry) => sum + entry.fileSize, 0) > MAX_BYTES) {
    throw new BrandError("oversized brand bundle");
  }
  for (const entry of archive.entries) {
    safeName(entry.filename);
    if (isDir(entry) || isSymlink(entry)) {
      throw new BrandError("brand bundle must contain regular files only");
    }
  }
  return names;
}

export type Files = Map<string, Uint8Array>;

export function validateManifest(manifest: unknown, files: Files): void {
  const version = table(manifest)["version"] ?? "";
  if (table(manifest)["schema"] !== 1 || typeof version !== "string" || !VERSION.test(version)) {
    throw new BrandError("unsupported brand manifest or version");
  }
  const records = field(manifest, "files");
  const names = Object.keys(isTable(records) ? records : {});
  if (names.length !== files.size || names.some((name) => !files.has(name))) {
    throw new BrandError("brand manifest does not match archive contents");
  }
  for (const name of names) {
    const record = field(records, name);
    const data = files.get(name) ?? new Uint8Array();
    if (field(record, "sha256") !== digest(data) || field(record, "bytes") !== data.length) {
      throw new BrandError(`brand asset checksum mismatch: ${name}`);
    }
  }
}

export function unpack(data: Uint8Array): { manifest: Table; files: Files } {
  if (data.length > MAX_BYTES) throw new BrandError("brand bundle exceeds size limit");
  const archive = new ZipArchive(data);
  archiveNames(archive);
  const files: Files = new Map(
    archive.entries.map((entry) => [entry.filename, archive.read(entry)]),
  );
  const raw = files.get("manifest.json");
  if (raw === undefined) throw new BrandError("'manifest.json'");
  files.delete("manifest.json");
  const manifest: unknown = JSON.parse(new TextDecoder().decode(raw));
  validateManifest(manifest, files);
  return { manifest: manifest as Table, files };
}

export function readBundle(path: string, expected: string): { manifest: Table; files: Files } {
  if (!/^[0-9a-f]{64}$/.test(expected)) throw new BrandError("a SHA-256 checksum is required");
  const data = new Uint8Array(readFileSync(path));
  if (digest(data) !== expected) throw new BrandError("brand bundle checksum mismatch");
  return unpack(data);
}

function atomicWrite(path: string, data: Uint8Array): void {
  mkdirSync(dirname(path), { recursive: true });
  const temporary = join(dirname(path), `.brand-${randomBytes(6).toString("hex")}`);
  try {
    writeFileSync(temporary, data, { flag: "wx", mode: 0o600 });
    chmodSync(temporary, 0o644);
    renameSync(temporary, path);
  } finally {
    rmSync(temporary, { force: true });
  }
}

type Changes = Map<string, Uint8Array | null>;

function applyChanges(changes: Changes): void {
  for (const [path, data] of changes) {
    if (data === null) {
      rmSync(path, { force: true });
    } else {
      atomicWrite(path, data);
    }
  }
}

function commitFiles(changes: Changes): void {
  const backups: Changes = new Map(
    [...changes.keys()].map((path) => [
      path,
      existsSync(path) ? new Uint8Array(readFileSync(path)) : null,
    ]),
  );
  try {
    applyChanges(changes);
  } catch (error) {
    applyChanges(backups);
    throw error;
  }
}

function obsoleteFiles(root: string, previous: unknown, targets: Record<string, string>): Changes {
  const removed: Changes = new Map();
  const records = isTable(previous) && "files" in previous ? previous["files"] : {};
  const kept = new Set(Object.values(targets));
  for (const record of Object.values(isTable(records) ? records : {})) {
    const name = field(record, "destination");
    if (kept.has(name as string)) continue;
    const path = assetDestination(root, name);
    if (existsSync(path) && digest(readFileSync(path)) !== field(record, "sha256")) {
      throw new BrandError(`refusing to remove edited brand asset: ${String(name)}`);
    }
    removed.set(path, null);
  }
  return removed;
}

export interface Lock {
  consumer: string;
  version: string;
  sha256: string;
  url: string;
  files: Record<string, { destination: string; sha256: string }>;
  schema: 1;
}

export function install(rootPath: string, archive: string, expected: string): Lock {
  const root = realpathSync(rootPath);
  const settings = config(root);
  const { manifest, files } = readBundle(archive, expected);
  const lockPath = destination(root, "brand.lock.json");
  const previous: unknown = existsSync(lockPath) ? readJson(lockPath) : {};
  const { targets } = settings;
  if (!Object.keys(targets).every((name) => files.has(name))) {
    throw new BrandError("brand release is missing required consumer assets");
  }
  const changes = obsoleteFiles(root, previous, targets);
  const records: Lock["files"] = {};
  for (const [name, target] of Object.entries(targets)) {
    const data = files.get(name) ?? new Uint8Array();
    changes.set(assetDestination(root, target), data);
    records[name] = { destination: target, sha256: digest(data) };
  }
  const version = String(manifest["version"]);
  const lock: Lock = {
    schema: 1,
    consumer: settings.consumer,
    version,
    sha256: expected,
    url: `${PUBLIC_BASE}/${version}/phux-brand.zip`,
    files: records,
  };
  // Commit the lock last. An interrupted installation fails verification and
  // is repaired by repeating the same checksum-pinned installation.
  changes.set(lockPath, encode(lock));
  commitFiles(changes);
  return lock;
}

export function check(rootPath: string): Lock {
  const root = realpathSync(rootPath);
  const settings = config(root);
  const lock = readJson(join(root, "brand.lock.json"));
  if (!isTable(lock) || lock["schema"] !== 1 || lock["consumer"] !== settings.consumer) {
    throw new BrandError("brand lock does not match consumer");
  }
  const locked = Object.keys(table(field(lock, "files")));
  const names = Object.keys(settings.targets);
  if (locked.length !== names.length || !names.every((name) => locked.includes(name))) {
    throw new BrandError("brand configuration changed; synchronize a release");
  }
  for (const [name, target] of Object.entries(settings.targets)) {
    const record = field(field(lock, "files"), name);
    if (field(record, "destination") !== target) {
      throw new BrandError(`brand destination changed: ${name}`);
    }
    if (digest(readFileSync(assetDestination(root, target))) !== field(record, "sha256")) {
      throw new BrandError(`brand asset drift: ${target}; update in phux-brand and synchronize`);
    }
  }
  return lock as unknown as Lock;
}

/** Download the pinned release from the public archive and reinstall it. */
export async function fetchRelease(rootPath: string, download = globalThis.fetch): Promise<Lock> {
  const root = resolve(rootPath);
  const lock = readJson(join(root, "brand.lock.json"));
  const version = field(lock, "version");
  const expectedUrl = `${PUBLIC_BASE}/${String(version)}/phux-brand.zip`;
  if (field(lock, "url") !== expectedUrl || typeof version !== "string" || !VERSION.test(version)) {
    throw new BrandError("unsupported brand download URL");
  }
  const response = await download(expectedUrl, {
    headers: { "User-Agent": "phux-brand/1", Accept: "application/zip" },
    signal: AbortSignal.timeout(60_000),
  });
  if (!response.ok) throw new BrandError(`HTTP Error ${response.status}: ${response.statusText}`);
  const data = await readCapped(response, MAX_BYTES + 1);
  if (data.length > MAX_BYTES) throw new BrandError("brand download exceeds size limit");
  const directory = mkdtempSync(join(tmpdir(), "phux-brand-"));
  try {
    const archive = join(directory, "brand.zip");
    writeFileSync(archive, data);
    return install(root, archive, String(field(lock, "sha256")));
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

/** At most `limit` bytes of a response body. */
async function readCapped(response: Response, limit: number): Promise<Uint8Array> {
  const chunks: Uint8Array[] = [];
  let size = 0;
  const body = (response.body ?? []) as AsyncIterable<Uint8Array>;
  for await (const chunk of body) {
    chunks.push(chunk);
    size += chunk.length;
    if (size >= limit) break;
  }
  return Buffer.concat(chunks).subarray(0, limit);
}
