import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, normalize } from "node:path";
import type { Api } from "../lib/github.ts";
import { take } from "./carried.ts";
import { git } from "../lib/git.ts";
import { repoPath } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import {
  APART,
  APART_OF_TESTS,
  compilerFrom,
  find,
  keyOf,
  renew,
  TRIED_COMPILER,
  triedCompiler,
  withImports,
} from "./same-rust.ts";

const file = (path: string, blob: string): string => `100644 blob ${blob}\t${path}`;
const key = (path: string, blob: string, ...others: string[]): string =>
  keyOf([file("Cargo.lock", "1"), file(path, blob)].join("\n"), others);

test("what cargo does not see makes no other phux", () => {
  for (const path of ["blood/desktop/desk.blood", ".github/workflows/blood.yml", "tools/main.ts"]) {
    expect(key(path, "1")).toBe(key(path, "2"));
  }
});

test("all else does, and so do the engine and the compiler", () => {
  const seen = ["crates/phux/src/lib.rs", "docs/building.md", "bloodless/new", "new.toml"];
  seen.push(".github/workflows/build-cli.yml", ".github/actions/blood-engine/action.yml");
  for (const path of seen) {
    expect(key(path, "1")).not.toBe(key(path, "2"));
  }
  expect(key("a", "1", "engine-1")).not.toBe(key("a", "1", "engine-2"));
});

// Whatever is built into phux from outside of the key has to be swapped in a kept one, as the terminal client and
// the page are (carried.ts), or count in the key. Else a kept phux goes out with an old copy of it.
test("nothing of what does not count is built into phux, but for the client and the page, which are swapped", () => {
  const files = git(["ls-files", "crates/**/*.rs"]).split("\n").filter(Boolean);
  const inside: string[] = [];
  const named = new Set<string>();
  for (const file of files) {
    const text = readFileSync(repoPath(file), "utf8");
    // Cargo itself says the others.
    if (file.endsWith("/build.rs")) {
      for (const [, name = ""] of text.matchAll(/"(?:cargo::?rerun-if-env-changed=)?(PHUX_\w+)"/g))
        named.add(name);
    }
    // The tests are no part of it. What they have in them counts for them alone.
    const apart = /\/tests\/|\/tests\.rs$/.test(file) ? APART_OF_TESTS : APART;
    const paths =
      /(?:include(?:_str|_bytes)?!\(|#\[path =)\s*(?:concat!\(\s*env!\("(\w+)"\),\s*)?"([^"]+)"/g;
    const found = [...text.matchAll(paths)];
    // One that is written in another way has to be taught to this test. A build script only writes such words.
    if (
      !file.endsWith("/build.rs") &&
      found.length !== (text.match(/include(?:_str|_bytes)?!\(|#\[path =/g)?.length ?? 0)
    ) {
      inside.push(`${file} includes a file in a way that is not known here`);
    }
    for (const [, root, path = ""] of found) {
      // What the build script wrote, and that is looked at below.
      if (root === "OUT_DIR") continue;
      const base = root === undefined ? dirname(file) : file.split("/", 2).join("/");
      const from = normalize(join(base, `./${path}`));
      if (apart.test(from)) inside.push(`${file} has ${from}`);
    }
    // A build script says its paths from the root or from its crate.
    if (!file.endsWith("/build.rs")) continue;
    for (const [, path = ""] of text.matchAll(/"([\w./-]+)"/g)) {
      const from = normalize(join(dirname(file), path));
      if ([path, from].some((each) => APART.test(`${each}/`))) inside.push(`${file} names ${path}`);
    }
  }
  expect(files.length).toBeGreaterThan(100);
  expect(inside).toEqual([]);
  // The library of blood-p2p, whose pin and build count.
  expect([...named].toSorted()).toEqual(["PHUX_BLOOD_CLIENT", "PHUX_P2P_DIR", "PHUX_WEB_PAGE"]);
});

test("the phone app and the action that compiles them make other tests", () => {
  const tests = (path: string, blob: string): string => keyOf(file(path, blob), [], APART_OF_TESTS);
  for (const path of ["clients/rune/ios/a.rs", ".github/actions/test-build/action.yml", "a.rs"]) {
    expect(tests(path, "1")).not.toBe(tests(path, "2"));
  }
  for (const path of ["blood/client/a.blood", ".github/workflows/blood.yml", "tools/main.ts"]) {
    expect(tests(path, "1")).toBe(tests(path, "2"));
  }
});

test("a phux comes from a green run of a push or a candidate, of a commit on main", () => {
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
      name: "phux",
      created_at: "2026-01-01T10:30:00Z",
      expired: false,
      digest: `sha256:${"0".repeat(64)}`,
      workflow_run: { id: 7, head_sha: "a" },
    };
    const github: Api = {
      json: (path) => (path.includes("/runs/") ? { ...good, ...run } : { artifacts: [artifact] }),
      bytes: () => new Uint8Array(),
    };
    return find("phux", github, () => landed ?? undefined)?.run;
  };
  expect(from({})).toBe("7");
  expect(from({ event: "push" })).toBe("7");
  expect(from({ status: "in_progress", conclusion: null })).toBeUndefined();
  expect(from({}, null)).toBeUndefined();
  expect(from({ conclusion: "failure" })).toBeUndefined();
  expect(from({ event: "pull_request" })).toBeUndefined();
  expect(from({ head_repository: { id: 2 } })).toBeUndefined();
  expect(from({ display_title: "only pool" })).toBeUndefined();
});

test("a note does not stand for an archive that came after it", () => {
  const own = { id: 1 };
  const run = { id: 7, head_sha: "a", created_at: "2026-01-01T10:00:00Z" };
  const artifact = (id: number, name: string, minute: number): object => ({
    id,
    name,
    created_at: `2026-01-01T10:${minute}:00Z`,
    expired: false,
    digest: `sha256:${"0".repeat(64)}`,
    workflow_run: { id: 7, head_sha: "a" },
  });
  const from = (minute: number) => {
    const github: Api = {
      json: (path) => {
        if (path.includes("/runs/7/artifacts"))
          return { artifacts: [artifact(9, "tests", minute)] };
        if (path.includes("/runs/")) return { ...run, head_repository: own, repository: own };
        return { artifacts: [artifact(8, "note", 30)] };
      },
      bytes: () => new Uint8Array(),
    };
    return find("note", github, () => "files", compilerFrom("7", false), "tests")?.zip;
  };
  expect(from(29)).toContain("artifacts/9/zip");
  expect(() => from(31)).toThrow("not exactly one tests");
});

test("only a trial takes a compiler that a branch made", () => {
  const of = (id: number, from = 1): object => ({
    id,
    head_repository: { id: from },
    repository: { id: 1 },
  });
  const [published, trial] = [compilerFrom("7", false), compilerFrom("7", true)];
  expect([of(7), of(8), of(7, 2), {}].map((run) => published(table(run)))).toEqual([
    true,
    false,
    false,
    false,
  ]);
  expect([of(7), of(8), of(8, 2), {}].map((run) => trial(table(run)))).toEqual([
    true,
    true,
    false,
    false,
  ]);
  const action = readFileSync(repoPath(".github/actions/blood-engine/action.yml"), "utf8");
  // Nothing is published of a run for which this is true, and refusal() and enginesOf() hold it away from the others.
  expect(action.replace(/\s+/g, " ")).toContain(
    "TRIAL: >- ${{ github.ref != 'refs/heads/main' && " +
      "(github.event_name == 'pull_request' || github.event.inputs.only != '') }}",
  );
  expect(action).not.toContain("actions/artifacts");
});

test("a push that is red elsewhere gives its compiler on, if that was tried", () => {
  const run = {
    id: 7,
    path: ".github/workflows/blood.yml",
    event: "push",
    head_branch: "main",
    head_sha: "a",
    status: "completed",
    conclusion: "failure",
    head_repository: { id: 1 },
    repository: { id: 1 },
  };
  const red = { name: "cli / build x86_64-unknown-linux-gnu", conclusion: "failure" };
  const green = TRIED_COMPILER.map((name) => ({ name, conclusion: "success" }));
  const gives = (over: object = {}, jobs: object[] = green, landed: string | null = "files") => {
    const github: Api = { json: () => ({ jobs: [...jobs, red] }), bytes: () => new Uint8Array() };
    return triedCompiler(table({ ...run, ...over }), github, () => landed ?? undefined);
  };
  expect(gives()).toBe(true);
  // phux 2.0 was made there, and what its compilers built was published.
  expect(gives({ head_branch: "BLOOD" })).toBe(true);
  expect(gives({}, green.slice(1))).toBe(false);
  for (const conclusion of ["failure", "skipped", "cancelled", null]) {
    expect(gives({}, [...green.slice(1), { name: TRIED_COMPILER[0], conclusion }])).toBe(false);
  }
  expect(gives({}, green, null)).toBe(false);
  expect(gives({ event: "workflow_dispatch" })).toBe(false);
  expect(gives({ head_branch: "a-candidate" })).toBe(false);
  expect(gives({ head_repository: { id: 2 } })).toBe(false);
  expect(gives({ path: ".github/workflows/else.yml" })).toBe(false);
});

// A job by another name is one that no push has, and each new pin would be compiled anew after a red one.
test("the jobs that try a compiler have these names", () => {
  const text = (name: string) => readFileSync(repoPath(`.github/workflows/${name}.yml`), "utf8");
  const blood = text("blood");
  for (const id of ["engine", "desk", "client", "app-tests"])
    expect(blood).toContain(`\n  ${id}:\n`);
  expect(blood).toContain("name: engine ${{ matrix.target }}");
  expect(blood).toContain("name: desktop\n");
  expect(text("blood-client")).toContain(
    "name: engine, terminal client and models, their own tests",
  );
  expect(text("desk-build")).toContain("\n  mac:\n");
  expect(text("blood-desktop")).toContain("app, ${{ inputs.part }}");
});

test("what builds the engine is all that its builder imports", () => {
  const files = withImports("tools/src/dev/blood.ts");
  expect(files).toContain("tools/src/dev/blood.ts");
  expect(files).toContain("tools/src/dev/shell.ts");
  // Only another of them imports this one.
  expect(withImports("tools/src/dev/blood-notice.ts")).toContain("tools/src/lib/output.ts");
  expect(files).toContain("tools/src/lib/output.ts");
});

/** A program that carries FILE after SIGN, with the room of a real one. */
function carrying(sign: string, file: string): Buffer {
  const numbers = Buffer.alloc(24);
  numbers.writeBigUInt64LE(BigInt(file.length), 8);
  const place = Buffer.alloc(256 * 1024);
  numbers.writeBigUInt64LE(BigInt(place.length), 16);
  place.write(file);
  return Buffer.concat([Buffer.from(sign), numbers, place]);
}

test("a kept phux with an older page gets the new one, or is not taken", () => {
  const root = mkdtempSync(join(tmpdir(), "phux-same-test."));
  const at = (name: string) => join(root, name);
  try {
    const client = carrying("phux carries its Blood UI here:\n", "old client");
    const page = carrying("phux carries its web page here:\n", "old page");
    writeFileSync(at("client"), "new client");
    writeFileSync(at("page"), "new page");
    writeFileSync(at("phux"), Buffer.concat([client, page]));
    renew(at("phux"), at("client"), at("page"));
    for (const what of ["client", "page"] as const) {
      take(what, at("phux"), at("out"));
      expect(readFileSync(at("out"), "utf8")).toBe(`new ${what}`);
    }
    const renewed = () => {
      renew(at("phux"), at("client"), at("page"));
    };
    // What fails here is compiled. First a page that has outgrown its place, then a phux from before the page.
    writeFileSync(at("page"), Buffer.alloc(256 * 1024 + 1));
    expect(renewed).toThrow("room for");
    writeFileSync(at("page"), "new page");
    writeFileSync(at("phux"), client);
    expect(renewed).toThrow("page");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
