import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Api } from "../lib/github.ts";
import { repoPath } from "../lib/repo.ts";
import { assetName, serverAssetName, TARGETS } from "../release/manifest.ts";
import { find, pick, refusal, unpack, TAKEN, type Product } from "./built.ts";

const SHA = "a".repeat(40);
const own = { id: 1 };
const run = {
  id: 7,
  path: ".github/workflows/blood.yml",
  event: "workflow_dispatch",
  status: "completed",
  conclusion: "success",
  display_title: "blood",
  head_sha: SHA,
  head_repository: own,
  repository: own,
  head_commit: { tree_id: "files" },
  created_at: "2026-01-01T10:00:00Z",
  // One job ran again, after the files came in.
  run_started_at: "2026-01-01T11:00:00Z",
};
const digest = (bytes: Uint8Array | string): string =>
  new Bun.CryptoHasher("sha256").update(bytes).digest("hex");

let root = "";
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "phux-built-test."));
});
afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

test("only a whole green run on the very commit may stand for the build", () => {
  expect(refusal(run, SHA, "files")).toBeUndefined();
  expect(refusal({ ...run, event: "push" }, SHA, "files")).toBeUndefined();
  for (const other of [
    { event: "pull_request" },
    { event: "pull_request_target" },
    { event: "workflow_run" },
    { event: "schedule" },
    { conclusion: "failure" },
    { conclusion: null },
    { status: "in_progress" },
    { path: ".github/workflows/next.yml" },
    { head_repository: { id: 2 } },
    { head_repository: null },
    { head_sha: "b".repeat(40) },
    { head_sha: null },
    { head_commit: { tree_id: "others" } },
    { display_title: "only pool" },
    { display_title: null },
  ]) {
    expect(refusal({ ...run, ...other }, SHA, "files")).toBeString();
  }
});

const artifact = {
  id: 3,
  name: "cli-x",
  expired: false,
  digest: `sha256:${digest("zip")}`,
  created_at: "2026-01-01T10:05:00Z",
  workflow_run: { id: 7, head_sha: SHA },
};

test("only the one artifact of the run counts, with GitHub's digest", () => {
  expect(pick([{ name: "cli-y" }, artifact], "cli-x", run)).toEqual({
    id: 3,
    digest: digest("zip"),
  });
  expect(() => pick([], "cli-x", run)).toThrow("not exactly one");
  expect(() => pick([artifact, artifact], "cli-x", run)).toThrow("not exactly one");
  for (const [other, why] of [
    [{ created_at: "2026-01-01T09:59:59Z" }, "older"],
    [{ created_at: null }, "older"],
    [{ expired: true }, "gone"],
    [{ expired: null }, "gone"],
    [{ workflow_run: { id: 8, head_sha: SHA } }, "another run"],
    [{ workflow_run: { id: 7, head_sha: "b".repeat(40) } }, "another run"],
    [{ digest: null }, "no digest"],
    [{ digest: `sha512:${digest("zip")}` }, "no digest"],
  ] as const) {
    expect(() => pick([{ ...artifact, ...other }], "cli-x", run)).toThrow(why);
  }
  expect(() => pick([artifact], "cli-x", { ...run, created_at: null })).toThrow("older");
});

const numbers = (...each: (readonly [bytes: 2 | 4, value: number])[]): Buffer =>
  Buffer.concat(
    each.map(([bytes, value]) => {
      const number = Buffer.alloc(bytes);
      number.writeUIntLE(value, 0, bytes);
      return number;
    }),
  );

/** A zip of FILES as they are, each with its sum unless SUMS says another. */
function zipped(files: Record<string, string>, sums: Record<string, string> = {}): Uint8Array {
  const all = Object.entries(files).flatMap(([name, text]) => [
    [name, text] as const,
    [`${name}.sha256`, `${sums[name] ?? digest(text)}  ${name}\n`] as const,
  ]);
  const local: Buffer[] = [];
  const central: Buffer[] = [];
  let at = 0;
  for (const [name, text] of all) {
    const head = numbers([2, 20], [2, 0], [2, 0], [4, 0x210000], [4, Bun.hash.crc32(text)]);
    const sizes = numbers([4, text.length], [4, text.length], [2, name.length], [2, 0]);
    const entry = Buffer.concat([numbers([4, 0x4034b50]), head, sizes, Buffer.from(name + text)]);
    const rest = numbers([2, 0], [2, 0], [2, 0], [4, 0], [4, at]);
    central.push(numbers([4, 0x2014b50], [2, 20]), head, sizes, rest, Buffer.from(name));
    local.push(entry);
    at += entry.length;
  }
  const index = Buffer.concat(central);
  const counted = [2, all.length] as const;
  const end = numbers([4, 0x6054b50], [2, 0], [2, 0], counted, counted, [4, index.length], [4, at]);
  return Buffer.concat([...local, index, end, numbers([2, 0])]);
}

test("bytes that GitHub did not record, other files and a wrong sum are refused", () => {
  const files = ["phux", "phux.sha256"];
  const into = join(root, "into");
  const good = zipped({ phux: "program" });
  expect(() => unpack(good, digest("other"), files, into)).toThrow("GitHub recorded");
  const more = zipped({ phux: "program", other: "" });
  expect(() => unpack(more, digest(more), files, into)).toThrow("it holds");
  const none = zipped({});
  expect(() => unpack(none, digest(none), files, into)).toThrow();
  const wrong = zipped({ phux: "program" }, { phux: digest("another") });
  expect(() => unpack(wrong, digest(wrong), files, into)).toThrow("not the file");
  rmSync(into, { recursive: true });
  unpack(good, digest(good), files, into);
  expect(readFileSync(join(into, "phux"), "utf8")).toBe("program");
});

/** GitHub with RUNS, whose artifacts are all ZIPS by name. */
function github(zips: Record<string, Uint8Array>, runs: readonly unknown[] = [run]): Api {
  const names = Object.keys(zips);
  const artifacts = Object.entries(zips).map(([name, zip], id) => ({
    ...artifact,
    id,
    name,
    digest: `sha256:${digest(zip)}`,
  }));
  return {
    json: (path) =>
      path.includes("/workflows/blood.yml/runs?") ? { workflow_runs: runs } : { artifacts },
    bytes: (path) => {
      const name = names[Number(/artifacts\/(\d+)\/zip$/.exec(path)?.[1])] ?? "";
      return zips[name] ?? new Uint8Array();
    },
  };
}

test("a run that took its archives is known by what the action leaves", () => {
  const action = readFileSync(repoPath(".github/actions/blood-built/action.yml"), "utf8");
  expect(action).toContain(`name: ${TAKEN}\n`);
});

test("both products for all targets come from one run, or nothing is left of it", () => {
  const into = join(root, "into");
  mkdirSync(into);
  const look = (from: Api, ...products: Product[]): string =>
    find(SHA, "files", products, into, from);
  const all: Record<string, Uint8Array> = {};
  for (const target of TARGETS) {
    const name = assetName("blood", SHA, target);
    const server = target.endsWith("-darwin") ? { [serverAssetName("blood", SHA)]: "app" } : {};
    all[`cli-${target}`] = zipped({ [name]: target, ...server });
    all[`desk-${target}`] = zipped({ [name.replace("phux-", "phux-desktop-")]: target });
  }
  const { "desk-aarch64-unknown-linux-gnu": last = new Uint8Array(), ...some } = all;
  expect(last.length).toBeGreaterThan(0);
  expect(look(github(some), "cli", "desk")).toBe("");
  expect(look(github(all, [{ ...run, event: "pull_request" }]), "cli")).toBe("");
  expect(look(github(all, []), "cli")).toBe("");
  expect(look(github({ ...all, [TAKEN]: zipped({}) }), "cli")).toBe("");
  // The one product's files under the other's name.
  const swapped = {
    ...all,
    "desk-aarch64-unknown-linux-gnu": all["cli-aarch64-unknown-linux-gnu"],
  };
  expect(look(github(swapped as typeof all), "cli", "desk")).toBe("");
  expect(readdirSync(into)).toEqual([]);

  expect(look(github(some), "cli")).toBe("7");
  const linux = ["cli-aarch64-unknown-linux-gnu", "cli-x86_64-unknown-linux-gnu"];
  expect(readdirSync(into).toSorted()).toEqual([...linux, "mac"]);
  rmSync(into, { recursive: true });
  mkdirSync(into);
  expect(look(github(all, [{ ...run, id: 9 }, run]), "cli", "desk")).toBe("7");
  expect(readdirSync(into)).toHaveLength(5);
  // Three archives, each with its sum.
  expect(readdirSync(join(into, "mac"))).toHaveLength(6);
});
