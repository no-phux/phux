// The unfinished 2.0 code sits behind the Cargo feature `line2`. The `blood`
// channel ships it. `next` ships green main every few hours, so nothing else may.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";
import { isTable } from "../lib/value.ts";

const BUILD = "packaging/build-release-binaries.sh";

const read = (path: string): string => readFileSync(repoPath(path), "utf8");

/** Files under each pattern, every one of which must find some. */
function scan(...globs: string[]): string[] {
  return globs.flatMap((glob) => {
    const found = [...new Glob(glob).scanSync({ cwd: ROOT, dot: true })];
    if (found.length === 0) throw new Error(`${glob} matches nothing`);
    return found;
  });
}

/** What a manifest does that turns `line2` on without being asked. */
function turnsOn(manifest: string): string[] {
  const toml = Bun.TOML.parse(manifest) as Record<string, unknown>;
  const features = isTable(toml["features"]) ? toml["features"] : {};
  const faults: string[] = [];
  for (const [name, enables] of Object.entries(features)) {
    if (name !== "line2" && JSON.stringify(enables).includes("line2")) faults.push(name);
  }
  // Every other mention is a dependency asking for it, except the `line2`
  // feature itself and a test that needs it.
  const dependencies = (table: Record<string, unknown>): void => {
    for (const [name, value] of Object.entries(table)) {
      if (!isTable(value) || name === "features") continue;
      if (JSON.stringify(value["features"] ?? []).includes("line2")) faults.push(name);
      dependencies(value);
    }
  };
  dependencies(toml);
  return faults;
}

test("no crate or app turns line2 on by itself", () => {
  const manifests = scan("Cargo.toml", "crates/*/Cargo.toml", "clients/*/Cargo.toml");
  expect(manifests.length).toBeGreaterThan(30);
  for (const path of manifests) expect([path, turnsOn(read(path))]).toEqual([path, []]);
});

test("only the blood channel is built with line2, and none with every feature", () => {
  const scripts = scan(
    "packaging/**/*.sh",
    "flake.nix",
    "nix/package.nix",
    ".github/workflows/*.yml",
    "tools/src/release/**/*.ts",
  );
  expect(scripts).toContain("packaging/build-release-binaries.sh");
  const named = scripts.filter((path) => /line2|phux2/.test(read(path)));
  // The others test what BUILD builds; the first only looks for the socket.
  const look = "packaging/blood-desktop/install-proof.sh";
  const nix = "nix/package.nix";
  // They try Neovim's plugin and the desktop app's page on a server of 2.0, and hand their phux
  // to nobody.
  const tried = [".github/workflows/blood-rest.yml", ".github/workflows/desk-page.yml"];
  const baselines = "packaging/test-release-cpu-baselines.sh";
  expect(named.toSorted()).toEqual([...tried, nix, look, BUILD, baselines]);
  for (const path of tried)
    expect([path, /upload-artifact|actions\/cache/.test(read(path))]).toEqual([path, false]);
  expect(read(look)).not.toContain("line2");
  const [before = "", ofBlood = "", after = ""] = read(BUILD).split(
    /^if \[\[ \$\{PHUX_BUILD_CHANNEL:-stable\} == blood \]\]; then$|^else$/m,
  );
  expect(ofBlood).toContain("features=(--features phux/line2)");
  for (const others of [before, after]) expect(others).not.toMatch(/line2|phux2/);
  expect(scripts.filter((path) => read(path).includes("--all-features"))).toEqual([]);
});

test("the check above would notice", () => {
  expect(turnsOn('[features]\ndefault = ["line2"]')).toEqual(["default"]);
  expect(turnsOn('[features]\nfast = ["phux-protocol/line2"]')).toEqual(["fast"]);
  expect(turnsOn('[dependencies]\np = { path = "p", features = ["line2"] }')).toEqual(["p"]);
  expect(turnsOn('[target."cfg(unix)".dependencies.p]\nfeatures = ["line2"]')).toEqual(["p"]);
  expect(turnsOn('[features]\nline2 = ["p/line2"]')).toEqual([]);
});

test("the phone's 2.0 view keeps the name that its store check looks for", () => {
  // phux-mobile's scripts/ios-build.sh refuses an app of BLOOD without this name.
  // Whoever renames it changes it there too.
  const view = read("clients/rune/src/ui/phone/navigation/two.rs");
  expect(view).toContain('"phone-two-session-head-');
});
