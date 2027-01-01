// Which phux a channel gives people: the one in Blood (build-cli.yml) or the one in Rust (build-rust.yml). `stable`
// changes in a commit of its own, which takes build-rust.yml, tools/src/blood/packed-rust.ts, the place for `client`
// in carried.ts and the list in guard.blood away.
import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { CHANNELS } from "../release/manifest.ts";
import { jobs, run, steps, workflow } from "./workflows.ts";

const FOLDER = ".github/workflows";
const read = (path: string): string => readFileSync(repoPath(path), "utf8");
const builders = { "build-cli.yml": "blood", "build-rust.yml": "rust" } as const;

/** Each call of a builder: who calls, for which channel, and which phux comes out. */
const calls = readdirSync(repoPath(FOLDER))
  .filter((file) => file.endsWith(".yml"))
  .flatMap((file) =>
    Object.values(jobs(workflow(file))).flatMap((lane) => {
      const called = (str(lane["uses"]) ?? "").split("/").at(-1) ?? "";
      const phux = Object.entries(builders).find(([name]) => name === called)?.[1];
      // build-rust.yml builds for no other channel.
      const channel = phux === "rust" ? "stable" : str(table(lane["with"])["channel"]);
      return phux === undefined ? [] : [{ file, channel, phux }];
    }),
  );

test("next and blood get the phux in Blood, and stable the one in Rust", () => {
  const given = new Set(calls.map(({ file, channel, phux }) => `${file}: ${channel} ${phux}`));
  expect([...given].toSorted()).toEqual([
    "blood.yml: blood blood",
    "next.yml: next blood",
    "release-build.yml: stable rust",
    "release-rehearsal.yml: stable rust",
    "release.yml: stable rust",
  ]);
});

test("a phux in Blood has the place of the one in use where a channel gives it out, and nowhere else", () => {
  const list = /^priv const IN_BLOOD: .* = \[(.*)\]$/m.exec(
    read("blood/config/place/guard.blood"),
  )?.[1];
  const said = (list ?? "").split(", ").map((word) => word.replaceAll('"', ""));
  const gets = new Set(calls.filter(({ phux }) => phux === "blood").map(({ channel }) => channel));
  expect(said.toSorted()).toEqual(CHANNELS.filter((channel) => gets.has(channel)).toSorted());
});

test("next gives out a build when somebody can go back from it to stable, and when blood.yml has passed", () => {
  const next = jobs(workflow("next.yml"));
  const [back, publish] = [table(next["back"]), table(next["publish"])];
  expect(steps(back).map(run).join("\n")).toContain("next-to-stable.sh dist");
  expect(back["continue-on-error"]).toBeUndefined();
  expect(JSON.stringify(back)).not.toContain("secrets");
  const targets = list(table(table(back["strategy"])["matrix"])["include"]).map(
    (leg) => str(table(leg)["target"]) ?? "",
  );
  expect(targets.toSorted()).toEqual([
    "aarch64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
  ]);
  expect(publish["needs"]).toEqual(["plan", "cli", "back"]);
  expect(publish["if"]).toBe(
    "${{ !cancelled() && needs.cli.result == 'success' && needs.back.result == 'success' }}",
  );
  const plan = steps(table(next["plan"])).map(run).join("\n");
  expect(plan).toContain("blood.yml is not green for $SHA");
});

test("each builder builds what it says", () => {
  const [blood, rust] = [read(`${FOLDER}/build-cli.yml`), read(`${FOLDER}/build-rust.yml`)];
  // Once for both Linux targets, and once on the Mac.
  expect(blood.match(/bun tools\/main\.ts blood-phux /g)).toHaveLength(2);
  expect(blood).not.toContain("build-release-binaries.sh");
  expect(rust).toContain('run: bash packaging/build-release-binaries.sh "$TARGET"\n');
  expect(rust.match(/^ +- (?:&|\*)compile$/gm)).toHaveLength(2);
  expect(rust).not.toMatch(/\bblood-phux\b|\bblood-edge\b|carried put edge|build-edge\.yml/);
  const script = read("packaging/build-release-binaries.sh");
  expect(script).toContain("cargo build --locked --release --bin");
  expect(script).toMatch(/^compile phux$/m);
});
