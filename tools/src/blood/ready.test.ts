import { expect, test } from "bun:test";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { git } from "../lib/git.ts";
import type { Api } from "../lib/github.ts";
import { repoPath, ROOT } from "../lib/repo.ts";
import {
  edge,
  forJudges,
  left,
  packages,
  packagesOf,
  testedOf,
  page,
  rustHere,
  tests,
  treeNow,
} from "./ready.ts";
import { nameOfPage, pageSources } from "./web-app.ts";

test("what is not committed counts, and git's own index stays as it is", () => {
  const before = git(["status", "--porcelain"]);
  const clean = treeNow(["docs/spec"]);
  const extra = `docs/spec/ready-test-${process.pid}.txt`;
  writeFileSync(join(ROOT, extra), "new");
  try {
    expect(treeNow(["docs/spec"])).toContain(extra);
    expect(treeNow(["crates/phux-edge"])).not.toContain(extra);
  } finally {
    rmSync(join(ROOT, extra));
  }
  expect(treeNow(["docs/spec"])).toBe(clean);
  expect(git(["status", "--porcelain"])).toBe(before);
});

test("another flag makes another build, and how many jobs there are does not", () => {
  // No compiler is asked: the job that runs this has none.
  const here = (env: Record<string, string>): string[] => rustHere(env, (argv) => argv.join(" "));
  const plain = here({});
  expect(here({ CARGO_BUILD_JOBS: "3", CARGO_TARGET_DIR: "/t", PATH: "/bin" })).toEqual(plain);
  for (const name of ["RUSTFLAGS", "CARGO_PROFILE_DEV_OPT_LEVEL", "CFLAGS", "GHOSTTY_DIR", "CC"])
    expect(here({ [name]: "x" })).not.toEqual(plain);
});

test("the page is made of the client and of what builds it, and of nothing else", () => {
  const named = (path: string, blob: string): string => nameOfPage(`100644 blob ${blob}\t${path}`);
  const into = ["blood/client/command.blood", "blood/web/page/main.ts", "blood/desktop/patches/a"];
  into.push(
    ".config/blood-toolchain.json",
    "tools/src/blood/web-app.ts",
    "tools/src/blood/desk.ts",
  );
  for (const path of into) expect([path, named(path, "1")]).not.toEqual([path, named(path, "2")]);
  for (const path of ["blood/server/conn.blood", "crates/phux/src/lib.rs", "blood/clients/a"])
    expect(named(path, "1")).toBe(named(path, "2"));
  const files = git(["ls-files", ...pageSources()]).split("\n");
  for (const one of pageSources())
    expect([one, files.some((file) => file === one || file.startsWith(`${one}/`))]).toEqual([
      one,
      true,
    ]);
});

test("an edge that a foreign branch left is not taken", () => {
  const asked: string[] = [];
  const sha = git([
    "-c",
    "user.name=a",
    "-c",
    "user.email=a@b",
    "commit-tree",
    "HEAD^{tree}",
    "-m",
    "another branch",
  ]).trim();
  const run = { id: 7, head_sha: sha, head_repository: { id: 1 }, repository: { id: 1 } };
  const artifact = { id: 8, name: "phux-edge-x", expired: false, workflow_run: { id: 7 } };
  const github: Api = {
    json: (path) => {
      asked.push(path);
      return path.includes("/runs/") ? run : { artifacts: [artifact] };
    },
    bytes: () => new Uint8Array(),
  };
  expect(left("phux-edge-x", "phux-edge", "/nowhere/phux-edge", github)).toBe(false);
  // It asked who had left it, and for nothing after that.
  expect(asked.at(-1)).toEndWith("/runs/7");
});

test("a file's package is the nearest", () => {
  expect(packages()).toContain("store/tool");
  expect(
    packagesOf(["blood/store/tool/a.blood", "blood/cli/x.blood", "blood/cli/y/z.blood"]),
  ).toEqual(["cli", "store/tool"]);
  expect(
    packagesOf(["blood/desktop/main.blood", "crates/phux/src/lib.rs", "blood/README.md"]),
  ).toEqual([]);
  expect(testedOf(["blood/tui/main.blood", "blood/wire/a.blood"])).toEqual(["wire"]);
});

// What a branch left may be of anybody who can push one.
test("nothing that CI builds or publishes takes what a side branch made", async () => {
  const was = process.env["CI"];
  process.env["CI"] = "true";
  try {
    expect(() => edge()).toThrow("CI says itself");
    expect(() => tests()).toThrow("CI says itself");
    await expect(page()).rejects.toThrow("CI says itself");
    const env = { CI: "true" };
    forJudges(env);
    expect(env).toEqual({ CI: "true" });
  } finally {
    if (was === undefined) delete process.env["CI"];
    else process.env["CI"] = was;
  }
  const folders = [".github/workflows", "packaging", "scripts"];
  const files = folders.flatMap((folder) =>
    readdirSync(repoPath(folder), { recursive: true, withFileTypes: true })
      .filter((file) => file.isFile())
      .map((file) => join(file.parentPath, file.name)),
  );
  // CI's own tests have a phux too, which looks for nothing: its edge is of that run, or there is none.
  const says =
    /blood-ready (?!page-name|phux target\/blood\/phux --without-page --(?:without-edge|edge target\/debug\/phux-edge)$)|just (?:build|run|test-blood)\b/m;
  const users = files.filter((file) => says.test(readFileSync(file, "utf8")));
  expect(users).toEqual([]);
});
