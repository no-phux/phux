// People get the phux that cargo builds. The one in Blood takes its place in a change of its own, which removes this
// file: no other may do it by the way.
import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const FOLDER = ".github/workflows";
const read = (name: string): string => readFileSync(repoPath(`${FOLDER}/${name}`), "utf8");
/** Whoever builds or publishes what people get. */
const SHIPS = ["build-cli.yml", "blood.yml", "blood-publish.yml", "next.yml", "release.yml"];
/** What builds phux in Blood or its edge, and what port.yml keeps of them. */
const IN_BLOOD =
  /\bblood-phux\b|\bblood-edge\b|carried put edge|port-program|\/(?:port|build-edge)\.yml\b/;

test("build-cli.yml compiles phux from Rust, for Linux and for the Mac", () => {
  const text = read("build-cli.yml");
  // The Mac has the same step.
  expect(text).toContain('run: bash packaging/build-release-binaries.sh "$TARGET"\n');
  expect(text.match(/^ +- (?:&|\*)compile$/gm)).toHaveLength(2);
  const script = readFileSync(repoPath("packaging/build-release-binaries.sh"), "utf8");
  expect(script).toContain("cargo build --locked --release --bin");
  expect(script).toMatch(/^compile phux$/m);
});

test("nothing that ships builds or takes the phux in Blood", () => {
  for (const name of SHIPS)
    expect(`${name}: ${IN_BLOOD.exec(read(name))?.[0]}`).toBe(`${name}: undefined`);
});

test("port.yml hands its programs to no other workflow", () => {
  for (const name of readdirSync(repoPath(FOLDER))) {
    if (name !== "port.yml") expect(read(name)).not.toContain("port-program");
  }
  // Under that name a build takes the phux of another run.
  expect(read("port.yml")).not.toContain("blood-same-rust keep");
});

test("no build of phux in Blood has the place of the phux in use", () => {
  const guard = readFileSync(repoPath("blood/config/place/guard.blood"), "utf8");
  const answer = /^priv fn may_take_over\(.*\{ match kind \{(.*)\} \}$/m.exec(guard)?.[1] ?? "";
  // Each kind of build is asked, and the answer to each is no.
  expect(answer.replaceAll(/[ .]/g, "")).toBe("Release=>false,Local|Dev=>false");
});
