// Keep frozen fixtures frozen.
//
// Each file under a frozen/ folder of fixtures (crates/*/tests/fixtures/ and
// blood/client/net/golden/) and crates/phux-server/tests/fixtures/upgrade-blob/
// is something a released image
// wrote and a later one must read. They are the only proof that a rename is
// safe, and a sweeping rename would otherwise rewrite the proof along with the
// code. Add a fixture; never edit or delete one (crates/phux-frozen). One moves,
// byte for byte, only with the code that reads it.
//
// The diff is from the merge base with origin/main to the working tree, so it
// needs origin/main fetched with history (the guards job checks out with
// fetch-depth: 0). Without a merge base this fails rather than passing unchecked.
import { expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";

const BLOB = "crates/phux-server/src/upgrade/blob.rs";
// The rest of the stored shapes: a field may move between these files.
const STORED = [
  BLOB,
  "crates/phux-server/src/upgrade/blob/native.rs",
  "crates/phux-server/src/upgrade/blob/server.rs",
  "crates/phux-server/src/upgrade/blob/v1.rs",
  "crates/phux-server/src/org_store/v1/launch.rs",
  "crates/phux-server/src/org_store/v1/receipts.rs",
  "crates/phux-server/src/org_store/v1/records.rs",
];
const FROZEN = [
  ":(glob)crates/*/tests/fixtures/frozen/**",
  ":(glob)blood/client/net/golden/frozen/**",
];
const FIELD = /^\s*(?:pub(?:\([a-z]+\))?\s+)?([a-z_][a-z0-9_]*):\s.*,\s*$/;

function mergeBase(base: string, cwd: string): string {
  try {
    return git(["merge-base", base, "HEAD"], cwd).trim();
  } catch {
    throw new Error(`frozen-fixtures: no merge base with ${base}, so nothing was checked`);
  }
}

// The format and the number of a fixture, whichever folder holds it.
function inFrozen(path: string): string {
  return path.slice(path.lastIndexOf("/frozen/") + 1);
}

function frozenFailures(base: string, cwd: string): string[] {
  const from = mergeBase(base, cwd);
  const changed = git(
    [
      "diff",
      "--name-only",
      "--no-renames",
      "--diff-filter=MDT",
      from,
      "--",
      ...FROZEN,
      "crates/phux-server/tests/fixtures/upgrade-blob",
    ],
    cwd,
  )
    .split("\n")
    .filter(Boolean);
  const kept = new Set(
    git(["ls-files", "--cached", "--others", "--exclude-standard", "--", ...FROZEN], cwd)
      .split("\n")
      .filter((path) => path !== "" && existsSync(join(cwd, path)))
      .map((path) => `${inFrozen(path)}\n${readFileSync(join(cwd, path), "utf8")}`),
  );
  const moved = (path: string) =>
    !existsSync(join(cwd, path)) &&
    kept.has(`${inFrozen(path)}\n${git(["show", `${from}:${path}`], cwd)}`);
  const edited = changed
    .filter((path) => !moved(path))
    .map(
      (path) =>
        `${path}: frozen fixture changed; restore it and freeze the new shape in a new fixture (crates/phux-frozen)`,
    );
  return [...edited, ...droppedFields(from, cwd)];
}

// Field names are the format, so a sweeping rename that reaches the stored types
// breaks a live upgrade or an organization store. Golden tests catch it after a
// full build; this catches it from the diff. A field may leave its file only if
// that file still has its old name, normally as `#[serde(rename = "old")]` or
// `alias`, or if this diff adds the name to another STORED file: a field that
// moved. A name another file already had is some other field. Removing a
// persisted field outright needs the same acknowledgement.
function droppedFields(from: string, cwd: string): string[] {
  const files = STORED.map((path) => {
    const full = join(cwd, path);
    const lines = git(["diff", "-U0", from, "--", path], cwd).split("\n");
    const changed = (sign: string) =>
      lines.filter((line) => line[0] === sign && line[1] !== sign).map((line) => line.slice(1));
    const text = existsSync(full) ? readFileSync(full, "utf8") : "";
    return { path, text, added: changed("+").join("\n"), removed: changed("-") };
  });
  return files.flatMap(({ path, text, removed }) => {
    const moved = files.filter((file) => file.path !== path).map((file) => file.added);
    const kept = [text, ...moved].join("\n");
    return removed.flatMap((line) => {
      const name = FIELD.exec(line)?.[1];
      if (name === undefined) return [];
      return new RegExp(`^\\s*(pub(\\([a-z]+\\))?\\s+)?${name}:|"${name}"`, "m").test(kept)
        ? []
        : [
            `${path}: persisted field ${name} left the stored types; keep the old name with #[serde(rename = "${name}")] so a file or blob a released server wrote still reads`,
          ];
    });
  });
}

test("frozen fixtures and persisted blob field names are unchanged since origin/main", () => {
  expect(frozenFailures("origin/main", ROOT)).toEqual([]);
});

test("an edited fixture or a bare persisted-field rename is refused", () => {
  const root = mkdtempSync(join(tmpdir(), "phux-frozen-fixtures-"));
  const write = (path: string, text: string) => {
    mkdirSync(join(root, dirname(path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  const commit = (message: string) => {
    git(["add", "-A"], root);
    git(["commit", "--quiet", "-m", message], root);
  };
  const blob = (fields: string) => write(BLOB, `pub struct Pane {\n${fields}}\n`);
  try {
    git(["init", "--quiet", "--initial-branch=main"], root);
    git(["config", "user.name", "Frozen Test"], root);
    git(["config", "user.email", "frozen@example.invalid"], root);
    git(["config", "core.hooksPath", "/dev/null"], root);
    git(["config", "commit.gpgsign", "false"], root);
    blob(
      "    pub terminal_id: u64,\n    pub(crate) grid_rows: u16,\n    #[serde(default)]\n    title: String,\n",
    );
    write("crates/phux-config/tests/fixtures/frozen/v1.toml", "a = 1\n");
    write("crates/phux-server/tests/fixtures/upgrade-blob/0001.json", "{}\n");
    commit("base");
    git(["checkout", "--quiet", "-b", "change"], root);
    expect(frozenFailures("main", root)).toEqual([]);

    write("crates/phux-config/tests/fixtures/frozen/v2.toml", "a = 2\n");
    expect(frozenFailures("main", root)).toEqual([]);
    write("crates/phux-config/tests/fixtures/frozen/v1.toml", "a = 3\n");
    rmSync(join(root, "crates/phux-server/tests/fixtures/upgrade-blob/0001.json"));
    expect(frozenFailures("main", root).map((failure) => failure.split(":")[0])).toEqual([
      "crates/phux-config/tests/fixtures/frozen/v1.toml",
      "crates/phux-server/tests/fixtures/upgrade-blob/0001.json",
    ]);
    git(["checkout", "--quiet", "--", "crates"], root);
    // Its reader is in Blood now: the same bytes there are the same proof.
    rmSync(join(root, "crates/phux-config/tests/fixtures/frozen/v1.toml"));
    write("blood/client/net/golden/frozen/v1.toml", "a = 3\n");
    expect(frozenFailures("main", root)).toHaveLength(1);
    write("blood/client/net/golden/frozen/v1.toml", "a = 1\n");
    expect(frozenFailures("main", root)).toEqual([]);
    rmSync(join(root, "blood"), { recursive: true });
    git(["checkout", "--quiet", "--", "crates"], root);

    blob(
      "    pub pane_id: u64,\n    pub(crate) grid_rows: u16,\n    #[serde(default)]\n    title: String,\n",
    );
    commit("rename");
    expect(frozenFailures("main", root)).toEqual([
      `${BLOB}: persisted field terminal_id left the stored types; keep the old name with #[serde(rename = "terminal_id")] so a file or blob a released server wrote still reads`,
    ]);

    blob(
      '    #[serde(rename = "terminal_id")]\n    pub pane_id: u64,\n    pub(crate) grid_rows: u16,\n    #[serde(default)]\n    title: String,\n',
    );
    commit("keep-name");
    expect(frozenFailures("main", root)).toEqual([]);

    blob(
      '    #[serde(rename = "terminal_id")]\n    pub pane_id: u64,\n    #[serde(default)]\n    title: String,\n    #[serde(default)]\n    pub(crate) grid_rows: u32,\n',
    );
    commit("reorder");
    expect(frozenFailures("main", root)).toEqual([]);

    // A stored row is held to the same rule, and a field may move to another file.
    const records = "crates/phux-server/src/org_store/v1/records.rs";
    write(records, "pub(crate) struct Row {\n    pub(crate) grid_rows: u16,\n}\n");
    write(
      BLOB,
      '    #[serde(rename = "terminal_id")]\n    pub pane_id: u64,\n    title: String,\n',
    );
    commit("move");
    expect(frozenFailures("main", root)).toEqual([]);
    git(["checkout", "--quiet", "-B", "main"], root);
    git(["checkout", "--quiet", "-b", "rows"], root);
    write(records, "pub(crate) struct Row {\n    pub(crate) rows: u16,\n}\n");
    commit("rename-row");
    expect(frozenFailures("main", root).map((failure) => failure.split(";")[0])).toEqual([
      `${records}: persisted field grid_rows left the stored types`,
    ]);

    // Another file's field of the same name does not excuse a rename.
    git(["checkout", "--quiet", "main"], root);
    git(["checkout", "--quiet", "-b", "same-name"], root);
    write(
      BLOB,
      '    #[serde(rename = "terminal_id")]\n    pub pane_id: u64,\n    grid_rows: u16,\n',
    );
    write(records, "pub(crate) struct Row {\n    pub(crate) grid_rows: u16,\n    title: u8,\n}\n");
    commit("two-titles");
    git(["checkout", "--quiet", "-B", "main"], root);
    git(["checkout", "--quiet", "-b", "rename-one"], root);
    write(records, "pub(crate) struct Row {\n    pub(crate) rows: u16,\n    title: u8,\n}\n");
    commit("rename-one");
    expect(frozenFailures("main", root).map((failure) => failure.split(";")[0])).toEqual([
      `${records}: persisted field grid_rows left the stored types`,
    ]);

    expect(() => frozenFailures("no-such-ref", root)).toThrow("no merge base with no-such-ref");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
