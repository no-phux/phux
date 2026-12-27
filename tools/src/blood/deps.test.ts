import { expect, test } from "bun:test";
import type { Api } from "../lib/github.ts";
import { find, keyOf, readLock, strangers } from "./deps.ts";

const lock = (phux: string, serde: string): string => `
[[package]]
name = "phux"
version = "${phux}"
dependencies = ["serde"]
[[package]]
name = "netwatch"
version = "1.0.0"
source = "git+https://github.com/no-phux/net-tools?rev=1#1"
[[package]]
name = "serde"
version = "${serde}"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "00"
[[package]]
name = "netwatch"
version = "0.9.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "01"
`;

test("only packages of crates.io are handed on, and a name that git has too is not", () => {
  const { names } = readLock(lock("1.0.0", "1.0.0"));
  expect([...names]).toEqual(["serde"]);
  const fine = ["release/build/serde/", "release/build/serde/0a/out/libserde.rlib"];
  const odd = [
    "release/build/phux/0a/out/libphux.rlib",
    "release/build/netwatch/0a/out/libnetwatch.rlib",
    "release/build/serde/../phux/0a",
    "release/phux",
    "/release/build/serde/0a",
    "../release/build/serde/0a",
    "release/build",
  ];
  expect(strangers([...fine, ...odd], names)).toEqual(odd);
});

test("the key follows the crates and the compiler, not phux's version", () => {
  const key = keyOf(readLock(lock("1.0.0", "1.0.0")), ["rustc 1"]);
  expect(keyOf(readLock(lock("1.0.1", "1.0.0")), ["rustc 1"])).toBe(key);
  expect(keyOf(readLock(lock("1.0.0", "1.0.1")), ["rustc 1"])).not.toBe(key);
  expect(keyOf(readLock(lock("1.0.0", "1.0.0")), ["rustc 2"])).not.toBe(key);
});

test("they come from a green package run of a commit on BLOOD", () => {
  const own = { id: 1 };
  const good = {
    id: 7,
    path: ".github/workflows/blood.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    display_title: "blood",
    head_sha: "a",
    head_repository: own,
    repository: own,
    head_commit: { tree_id: "files" },
    created_at: "2026-01-01T10:00:00Z",
  };
  const from = (run: object, landed: string | null = "files"): string | undefined => {
    const artifact = {
      id: 9,
      name: "deps",
      created_at: "2026-01-01T10:30:00Z",
      expired: false,
      digest: `sha256:${"0".repeat(64)}`,
      workflow_run: { id: 7, head_sha: "a" },
    };
    const github: Api = {
      json: (path) => (path.includes("/runs/") ? { ...good, ...run } : { artifacts: [artifact] }),
      bytes: () => new Uint8Array(),
    };
    return find("deps", github, () => landed ?? undefined)?.run;
  };
  expect(from({})).toBe("7");
  expect(from({}, null)).toBeUndefined();
  expect(from({ conclusion: "failure" })).toBeUndefined();
  expect(from({ event: "pull_request" })).toBeUndefined();
  expect(from({ head_repository: { id: 2 } })).toBeUndefined();
  expect(from({ display_title: "only pool" })).toBeUndefined();
});
