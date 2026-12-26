import { describe, expect, test } from "bun:test";
import { Classifier } from "./classify.ts";
import { classifyDetection, diffPaths, type Detection } from "./detect.ts";
import { classifyRuneMacos, releasePush, reusedMacos, runeMacosPlan } from "./rune-macos.ts";

const classifier = new Classifier();

test("release pushes have their own queue without reclassifying native coverage", () => {
  const paths = [
    "clients/rune/Cargo.toml",
    "clients/rune/Cargo.lock",
    "clients/rune/RELEASE_NOTES.md",
    "clients/rune/news.json",
  ];
  expect(releasePush("push", { kind: "paths", paths })).toBe(true);
  expect(releasePush("push", { kind: "release-metadata" })).toBe(true);
  expect(releasePush("push", { kind: "paths", paths: [".release-please-manifest.json"] })).toBe(
    true,
  );
  expect(releasePush("push", { kind: "paths", paths: ["clients/rune/Cargo.toml"] })).toBe(false);
  expect(releasePush("pull_request", { kind: "paths", paths })).toBe(false);
  expect(releasePush("push", { kind: "full", reason: "missing history" })).toBe(false);
});

const standalone = (paths: string[]) =>
  runeMacosPlan(classifyRuneMacos({ kind: "paths", paths }, false), "push");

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
])("the real paths of %s select macOS: %p", (rev, wanted) => {
  expect(standalone(diffPaths(`${rev}^`, rev)).macos).toBe(wanted);
});

test("standalone ci.yml is not an Apple input, but its qualified queue child keeps coverage", () => {
  const detection = { kind: "paths", paths: [".github/workflows/ci.yml"] } satisfies Detection;
  expect(runeMacosPlan(classifyRuneMacos(detection, false), "push").coverage).toBe("");
  expect(runeMacosPlan(classifyRuneMacos(detection, true), "push").coverage).toBe("macos,rune_ios");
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
  expect(standalone([path]).coverage).toBe("macos,rune_ios");
});

test("an empty diff and Rune's real release commit start both Apple legs", () => {
  expect(runeMacosPlan(classifier.classify([]), "push").coverage).toBe("macos,rune_ios");
  const paths = diffPaths("cb958c31a^", "cb958c31a");
  expect(releasePush("push", { kind: "paths", paths })).toBe(true);
  expect(standalone(paths).coverage).toBe("macos,rune_ios");
});

describe("the Rune iOS simulator leg", () => {
  test("marketplace releases keep integration checks and qualify both Apple legs", () => {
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
    expect(runeMacosPlan(release, "push").coverage).toBe("macos,rune_ios");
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
      macos: false,
      ios: false,
      coverage: "",
    });
  });

  test("main policy always runs both legs, and nothing without Rune does", () => {
    const run = runeMacosPlan(closure, "push");
    expect(run).toMatchObject({ macos: true, ios: true });
    expect(run.coverage.split(",")).toEqual(["macos", "rune_ios"]);
    const docs = classifier.classify(["docs/SETUP.md"]);
    expect(runeMacosPlan(docs, "push")).toMatchObject({
      macos: false,
      ios: false,
      coverage: "",
    });
  });

  test("a reused main tree launches no macOS leg and keeps the coverage it matched", () => {
    const planned = runeMacosPlan(direct, "push");
    expect(reusedMacos(planned)).toMatchObject({ macos: false, ios: false });
    expect(planned.coverage).toContain("rune_ios");
  });

  test("a nightly or dispatch of the whole tree runs both legs", () => {
    const full = classifier.classify([]);
    expect(runeMacosPlan(full, "push")).toMatchObject({ macos: true, ios: true });
  });
});
