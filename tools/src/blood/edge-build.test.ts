import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { git } from "../lib/git.ts";
import type { Api } from "../lib/github.ts";
import { ROOT } from "../lib/repo.ts";
import {
  check,
  counts,
  crates,
  databases,
  forgotten,
  look,
  nameOf,
  nearly,
  roomIn,
  TARGETS,
  targetsOf,
  WORKFLOW,
} from "./edge-build.ts";

const own = crates();
const named = (path: string, blob: string, target = TARGETS[0] ?? ""): string =>
  nameOf(target, `100644 blob 1\tCargo.lock\n100644 blob ${blob}\t${path}`, own);

test("our crates in the edge are those it is compiled with, and no others", () => {
  expect(own).toContain("crates/phux-edge");
  // Only phux-dial's own manifest names it, by way of the workspace.
  expect(own).toContain("crates/phux-protocol");
  // Of phux, and of tests alone.
  for (const other of ["crates/phux", "crates/phux-server", "crates/phux-wire-fixtures"])
    expect(own).not.toContain(other);
});

test("what goes into the edge makes another one, and nothing else does", () => {
  const into = ["crates/phux-pairing/src/main.rs", "crates/phux-dial/Cargo.toml", "Cargo.toml"];
  into.push("rust-toolchain.toml", ".cargo/config.toml", "packaging/build-release-binaries.sh");
  for (const path of [...into, WORKFLOW]) expect(named(path, "1")).not.toBe(named(path, "2"));
  const not = ["crates/phux/src/lib.rs", "blood/server/main.blood", "CHANGELOG.md"];
  not.push("crates/phux-edge/tests/door.rs", "crates/phux-edge/COMMANDS.md");
  for (const path of [...not, "crates/phux-edge-new/a.rs", ".github/workflows/build-cli.yml"])
    expect(named(path, "1")).toBe(named(path, "2"));
  expect(named("Cargo.toml", "1", TARGETS[1])).not.toBe(named("Cargo.toml", "1"));
});

test("a numbered release takes an edge of its own run alone", () => {
  const was = process.env["GITHUB_RUN_ID"];
  // Green, and of a commit on main.
  const run = {
    path: ".github/workflows/blood.yml",
    event: "push",
    status: "completed",
    conclusion: "success",
    display_title: "blood",
    head_sha: "a",
    head_repository: { id: 1 },
    repository: { id: 1 },
    head_commit: { tree_id: "files" },
    created_at: "2026-01-01T10:00:00Z",
  };
  const from = (id: number, channel: string): string | undefined => {
    const github: Api = {
      json: (path) => {
        if (path.includes("/runs/")) return { id, ...run };
        const name = new URL(path, "https://a").searchParams.get("name");
        const digest = `sha256:${"0".repeat(64)}`;
        const made = { created_at: "2026-01-01T10:30:00Z", expired: false, digest };
        return { artifacts: [{ id: 9, name, ...made, workflow_run: { id, head_sha: "a" } }] };
      },
      bytes: () => new Uint8Array(),
    };
    return look(TARGETS[0] ?? "", channel, github, () => "files")?.run;
  };
  process.env["GITHUB_RUN_ID"] = "7";
  try {
    expect([from(7, "stable"), from(8, "stable")]).toEqual(["7", undefined]);
    expect([from(7, "next"), from(8, "next")]).toEqual(["7", "8"]);
  } finally {
    if (was === undefined) delete process.env["GITHUB_RUN_ID"];
    else process.env["GITHUB_RUN_ID"] = was;
  }
});

test("all that counts besides the crates is there", () => {
  const files = git(["ls-files"]).split("\n");
  const besides = files.filter((file) => counts(file, []));
  for (const file of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", WORKFLOW])
    expect(besides).toContain(file);
  expect(besides.filter((file) => file.startsWith("packaging/"))).toHaveLength(3);
});

test("a file that cargo saw and that does not count is named", () => {
  const list = [
    join(ROOT, "crates/phux-pairing/src/main.rs"),
    join(ROOT, "crates/phux-agent-rules/src/a\\ b.txt"),
    join(ROOT, "target/release/build/x/out/made.rs"),
    "/home/somebody/.cargo/registry/src/x/lib.rs",
    join(ROOT, "docs/words.txt"),
  ].join(" ");
  expect(forgotten(`${ROOT}/target/release/phux-edge: ${list}\n`, own)).toEqual(["docs/words.txt"]);
  expect(() => check(join(ROOT, "no/phux-edge"))).toThrow("cargo has not said");
});

test("a database in the edge is named once", () => {
  const tree =
    "phux-pairing v2.0.2 (/x)\nrusqlite v0.41.1\nlibsqlite3-sys v0.38.0\nrusqlite v0.41.1 (*)\n";
  expect(databases(tree)).toEqual(["rusqlite", "libsqlite3-sys"]);
  expect(databases("phux-pairing v2.0.2 (/x)\nserde v1.0.0\n")).toEqual([]);
});

test("an edge that has no room in phux is refused, and a nearly full one is said", () => {
  const room = roomIn(readFileSync(join(ROOT, "blood/inside/inside.c"), "utf8"));
  expect(room).toBe(48 * 2 ** 20);
  expect(() => roomIn("")).toThrow("how much room");
  expect(nearly(room / 2, room)).toBeUndefined();
  expect(nearly(room, room)).toContain(`room for ${room}`);
  expect(() => nearly(room + 1, room)).toThrow(`${room + 1} bytes`);
});

test("each system that is asked for has a job, and a Mac only its own", () => {
  expect(targetsOf("all")).toEqual(TARGETS);
  expect(targetsOf("macos")).toEqual(["aarch64-apple-darwin"]);
  expect([...targetsOf("linux"), ...targetsOf("macos")]).toEqual(TARGETS);
  expect(() => targetsOf("windows")).toThrow();
});
