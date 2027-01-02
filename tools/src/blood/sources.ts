// The C that others wrote and that our Blood packages are compiled with. It is fetched, and not in the repository.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from "node:fs";
import { basename, extname, join } from "node:path";
import { step, sha256 } from "../dev/blood.ts";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { cacheDirectory } from "./desk.ts";

export interface Source {
  /** The file that says which release, and its checksum. */
  readonly pin: string;
  /** Where its makers publish it. */
  readonly from: RegExp;
  /** The package that takes it from its `vendor/`. */
  readonly to: string;
  readonly unpack: readonly string[];
  /** What of the archive is taken, when that is not all. */
  readonly part?: string;
}

/** The one that the Rust server is built with. */
export const SQLITE: Source = {
  pin: ".config/sqlite.json",
  from: /^https:\/\/sqlite\.org\/\d{4}\/sqlite-amalgamation-\d+\.zip$/,
  to: "blood/store",
  unpack: ["unzip", "-q"],
};
/** Lua 5.1 as the Rust command line has it: with the fixes that came after the last release of 5.1. */
export const LUA: Source = {
  pin: ".config/lua.json",
  from: /^https:\/\/static\.crates\.io\/crates\/lua-src\/lua-src-[\d.]+\.crate$/,
  to: "blood/lua",
  unpack: ["tar", "-xzf"],
  part: "lua-5.1.5",
};
export const SOURCES = [SQLITE, LUA];

export interface Pin {
  readonly url: string;
  readonly sha256: string;
}

export function parsePin(source: Source, text: string): Pin {
  const root = table(JSON.parse(text));
  const url = str(root["url"]) ?? "";
  const digest = str(root["sha256"]) ?? "";
  if (!source.from.test(url))
    throw new Failure(`${source.pin}: url must be a release of its makers`);
  if (!/^[0-9a-f]{64}$/.test(digest))
    throw new Failure(`${source.pin}: sha256 must be a whole checksum`);
  return { url, sha256: digest };
}

export const pinOf = (source: Source): Pin =>
  parsePin(source, readFileSync(join(ROOT, source.pin), "utf8"));

/** Puts them where the packages take them from, unless they are there. */
export function sources(all: readonly Source[] = SOURCES): void {
  for (const source of all) {
    const pin = pinOf(source);
    const name = basename(pin.url, extname(pin.url));
    const kept = join(cacheDirectory(), name);
    if (!existsSync(kept)) fetchSource(source, pin, name, kept);
    const vendor = join(ROOT, source.to, "vendor");
    mkdirSync(vendor, { recursive: true });
    const from = join(kept, source.part ?? "");
    step(["rsync", "-a", "--checksum", "--delete", `${from}/`, `${vendor}/`], ROOT);
  }
}

function fetchSource(
  source: Source,
  { url, sha256: digest }: Pin,
  name: string,
  kept: string,
): void {
  status("info", `fetching ${name}`);
  mkdirSync(cacheDirectory(), { recursive: true });
  const stage = mkdtempSync(`${kept}.`);
  try {
    const archive = join(stage, "archive");
    step(
      [
        "curl",
        "-fsSL",
        "--retry",
        "3",
        "--retry-all-errors",
        "--connect-timeout",
        "20",
        url,
        "-o",
        archive,
      ],
      stage,
    );
    if (sha256(archive) !== digest) throw new Failure(`${url}: checksum mismatch`);
    step([...source.unpack, archive], stage);
    renameSync(join(stage, name), kept);
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}
