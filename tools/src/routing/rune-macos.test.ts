import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { Classifier } from "./classify.ts";
import { classifyDetection, diffPaths, type Detection } from "./detect.ts";
import { classifyRuneMacos, releasePush, reusedMacos, runeMacosPlan } from "./rune-macos.ts";

const classifier = new Classifier();

test("release pushes have their own group without reclassifying native coverage", () => {
  const paths = [".release-please-manifest.json"];
  expect(releasePush("push", { kind: "release-metadata" })).toBe(true);
  expect(releasePush("push", { kind: "paths", paths })).toBe(true);
  expect(releasePush("push", { kind: "paths", paths: ["clients/rune/Cargo.toml"] })).toBe(false);
  expect(releasePush("pull_request", { kind: "paths", paths })).toBe(false);
  expect(releasePush("push", { kind: "full", reason: "missing history" })).toBe(false);
});

const standalone = (paths: string[]) =>
  runeMacosPlan(classifyRuneMacos({ kind: "paths", paths }), "push");

test.each([
  // The release builder and icount baseline are not Rune inputs.
  ["cc778063e", false],
  ["9879b811b", false],
  // These Bun-pin files are inputs: setup-bun reads mise.toml on every Apple
  // job. Path routing cannot distinguish the mbx-only edit in the same file.
  ["4f86f99a5", true],
  ["b7719ff05", true],
  // This commit also changed rune-host and rune-build.yml, not only ci.yml.
  ["2639fda47", true],
])("the real paths of %s select the iOS build: %p", (rev, wanted) => {
  expect(standalone(diffPaths(`${rev}^`, rev)).ios).toBe(wanted);
});

test("ci.yml is not an Apple input", () => {
  const detection = { kind: "paths", paths: [".github/workflows/ci.yml"] } satisfies Detection;
  expect(runeMacosPlan(classifyRuneMacos(detection), "push").coverage).toBe("");
  // The general classifier still selects every Linux lane for ci.yml.
  expect(classifier.classify(detection.paths).needed.has("rune")).toBe(true);
});

test.each([
  "clients/rune/src/main.rs",
  "crates/phux-config-core/src/lib.rs",
  "crates/phux-protocol/src/lib.rs",
  "crates/phux-client-runtime/src/lib.rs",
  "rust-toolchain.toml",
  ".github/actions/rune-host/action.yml",
  "new-product/source.xyz",
])("an Apple build, toolchain, action or unknown input must start: %s", (path) => {
  expect(standalone([path]).coverage).toBe("rune_ios");
});

test("what the iPhone app's Blood view is built from starts the iOS build", () => {
  // 4637a381ec changed what the phone shows, and its run built nothing.
  const paths = ["blood/phone/phone.blood", "blood/desktop/app/slide.blood"];
  for (const path of paths) expect(standalone([path]).coverage).toBe("rune_ios");
  const desk = readFileSync(repoPath("tools/src/blood/desk.ts"), "utf8");
  const copied = [...desk.matchAll(/^ {6}"(blood\/\w+)",$/gm)].map(([, folder]) => folder);
  expect(copied).toContain("blood/phone");
  // Only the browser's page is made of this one.
  for (const folder of copied.filter((each) => each !== "blood/web")) {
    expect(standalone([`${folder}/new.blood`]).coverage).toBe("rune_ios");
  }
  const seen = new Set(["tools/src/blood/phone.ts"]);
  for (const path of seen) {
    const script = new Bun.Transpiler({ loader: "ts" });
    for (const { path: from } of script.scanImports(readFileSync(repoPath(path), "utf8"))) {
      if (from.startsWith(".")) seen.add(join(dirname(path), from));
    }
  }
  const missed = [...seen].filter((path) => standalone([path]).coverage === "");
  expect(missed).toEqual([]);
});

test("an empty diff starts the iOS build", () => {
  expect(runeMacosPlan(classifier.classify([]), "push").coverage).toBe("rune_ios");
});

describe("the Rune iOS simulator leg", () => {
  test("marketplace releases keep integration checks and qualify the iOS build", () => {
    const paths = [
      ".grok-plugin/marketplace.json",
      ".release-please-manifest.json",
      "integrations/grok/.grok-plugin/plugin.json",
      "integrations/grok/CHANGELOG.md",
      "integrations/grok/package.json",
    ];
    const detection = { kind: "paths", paths } as const;
    const ci = classifyDetection(detection);
    expect(ci.needed.has("integrations")).toBe(true);
    expect(ci.needed.has("rune")).toBe(false);
    const release = classifyDetection(detection, "qualify-rune");
    expect(runeMacosPlan(release, "push").coverage).toBe("rune_ios");
    expect(runeMacosPlan(release, "pull_request").coverage).toBe("");
    const plugin = classifyDetection(
      { kind: "paths", paths: ["integrations/grok/package.json"] },
      "qualify-rune",
    );
    expect(runeMacosPlan(plugin, "push").coverage).toBe("");
  });

  const closure = classifier.classify(["crates/phux-protocol/src/lib.rs"]);
  const direct = classifier.classify(["clients/rune/src/main.rs"]);

  test("a pull request never claims Apple coverage, even when native inputs moved", () => {
    expect(runeMacosPlan(closure, "pull_request")).toMatchObject({
      ios: false,
      coverage: "",
    });
  });

  test("main always runs it, and nothing without Rune does", () => {
    const run = runeMacosPlan(closure, "push");
    expect(run).toMatchObject({ ios: true });
    expect(run.coverage).toBe("rune_ios");
    const docs = classifier.classify(["docs/SETUP.md"]);
    expect(runeMacosPlan(docs, "push")).toMatchObject({
      ios: false,
      coverage: "",
    });
  });

  test("a reused main tree launches nothing and keeps the coverage it matched", () => {
    const planned = runeMacosPlan(direct, "push");
    expect(reusedMacos(planned)).toMatchObject({ ios: false });
    expect(planned.coverage).toContain("rune_ios");
  });

  test("a dispatch of the whole tree runs it", () => {
    const full = classifier.classify([]);
    expect(runeMacosPlan(full, "push")).toMatchObject({ ios: true });
  });
});
