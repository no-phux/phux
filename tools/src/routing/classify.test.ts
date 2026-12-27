import { expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { workspaceMembers } from "../lib/cargo.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { Classifier, toOutputs, type Classification } from "./classify.ts";
import { routes, SURFACES, type Surface } from "./routes.ts";

const classifier = new Classifier();
const ALL: Surface[] = [...SURFACES];

test("the root justfile holds only imports and default", () => {
  // A product recipe there would classify as cheap and skip its lane.
  const recipes = readFileSync(resolve(ROOT, "justfile"), "utf8")
    .split("\n")
    .filter((line) => line.trim() !== "" && !/^(import |#|\[|\s|default:)/.test(line))
    .filter((line) => line.includes(":"));
  expect(recipes).toEqual([]);
});

function lanes(paths: string[]): Surface[] {
  const { needed } = classifier.classify(paths);
  return SURFACES.filter((surface) => needed.has(surface));
}

function rustSources(dir: string): string[] {
  return readdirSync(dir, { recursive: true, encoding: "utf8" })
    .filter((path) => path.endsWith(".rs"))
    .map((path) => join(dir, path));
}

/** Assert one Classification field for each diff. */
function expectField<K extends keyof Classification>(
  field: K,
  cases: [string[], Classification[K]][],
): void {
  for (const [paths, want] of cases) {
    expect([paths, classifier.classify(paths)[field]]).toEqual([paths, want]);
  }
}

test.each<[string[], Surface[]]>([
  [[], ALL],
  [["new-product/source.xyz"], ALL],
  [["docs/releasing.md"], []],
  [["README.md"], ["phux"]],
  [["docs/spec/wire-schema.json"], ["phux"]],
  [["docs/spec/wire-schema-2.json"], ["phux"]],
  [["docs/spec/config.schema.json"], ["phux"]],
  [["docs/getting-started.md"], ["rune"]],
  [["docs/reference/app-keys.md"], ["phux", "rune"]],
  [["docs/agent-reference.md"], ["phux"]],
  [["examples/agents/06-client.sh"], ["phux"]],
  [["docs/consumers/agents.md"], []],
  [["CHANGELOG.md"], []],
  [[".agents/skills/using-phux/SKILL.md"], ["phux"]],
  [[".agents/skills/using-phux-tools/SKILL.md"], ["integrations"]],
  [["distros/starter/starter.toml"], ["phux"]],
  [["plugins/agent-tools/phux-plugin.toml"], ["phux"]],
  [["plugins/continuum/scripts/autosave.sh"], ["phux"]],
  [["plugins/nvim/src/daemon/delivery.rs"], ["phux", "native"]],
  [["plugins/nvim/tests/attached.py"], ["phux", "native"]],
  [["plugins/nvim/build.py"], ["phux", "native"]],
  [["examples/plugins/theme-pack/phux-plugin.toml"], ["phux"]],
  [["examples/plugins/agent-board/ui.js"], ["phux", "rune"]],
  [["examples/agents/tests/examples-smoke.sh"], ["phux"]],
  [["clients/phux-web/src/lib.rs"], ["web"]],
  [["tools/src/web/browser.ts"], ["web"]],
  [["clients/phux-web/vendor/ghostty-vt.wasm"], ["web", "web_engine"]],
  [["integrations/pi/src/index.ts"], ["integrations"]],
  [["tools/src/policy/npm-audit-gate.ts"], ["integrations"]],
  [["tools/src/policy/npm-audit-allow.json"], ["integrations"]],
  [["tools/src/policy/file-tokens.ts"], []],
  [[".agents/lib/phux-agent.sh"], ["integrations"]],
  [["integrations/muse/SKILL.md"], ["integrations"]],
  [["integrations/claude/skills/phux/SKILL.md"], ["integrations"]],
  [["crates/phux-server/src/lib.rs"], ["phux", "web"]],
  [["crates/phux-config-core/src/lib.rs"], ["phux", "web", "rune"]],
  [["crates/phux-config/src/lib.rs"], ["phux", "web", "rune"]],
  [["crates/phux-plugin/src/lib.rs"], ["phux", "web", "rune"]],
  [["crates/phux-tui/src/lib.rs"], ["phux", "web"]],
  [["crates/phux-mcp/tests/golden/catalog.json"], ["phux", "integrations"]],
  [["crates/phux-client/src/lib.rs"], ["phux", "web"]],
  [["crates/phux-protocol/Cargo.toml"], ["phux", "web", "native", "rune"]],
  [["crates/phux-protocol/src/lib.rs"], ["phux", "web", "rune"]],
  [["crates/phux-protocol/tests/wire.rs"], ["phux"]],
  [["crates/phux-mcp/src/lib.rs"], ["phux"]],
  [["crates/phux/build.rs"], ["phux", "web", "native"]],
  [["Cargo.toml"], ["phux", "web", "native", "rune"]],
  [["Cargo.lock"], ["phux", "web", "native"]],
  [["mise.toml"], ALL],
  [["flake.nix"], ["phux", "web", "integrations"]],
  [["nix/toolchain-pins.nix"], ["phux", "web", "integrations"]],
  [["benchmarks/icount-baseline.json"], []],
  [[".config/zig-toolchain.json"], ["phux", "web", "web_engine", "native", "rune"]],
  [["tools/src/dev/setup.ts"], ["web_engine", "native", "rune"]],
  [["tools/src/dev/toolchain.ts"], ["web_engine", "native", "rune"]],
  [["tools/main.ts"], ["web", "web_engine", "native", "rune"]],
  [["scripts/install-windows.ps1"], []],
  [["install/test-install-windows.ps1"], []],
  [["install/test-windows-wsl.ps1"], []],
  [["install/test-windows-mcp.ts"], []],
  [["install/test-windows-terminal.py"], []],
  [["install/test.sh"], []],
  [["install/test-install.sh"], ALL],
  [["install/src/main.sh"], ALL],
  [[".github/workflows/windows-wsl.yml"], []],
  [["just/unknown.just"], ALL],
  [["packaging/release-manifest/stable.json"], ["phux"]],
  [["packaging/build-release-binaries.sh"], []],
  [["packaging/check-release-version.sh"], []],
  [["packaging/test-release-cpu-baselines.sh"], []],
  [["packaging/skills/test-export.sh"], []],
  [["packaging/setup-linux-release-userspace.sh"], []],
  [["packaging/check-binary-portability.sh"], ["rune"]],
  [["packaging/pack-release.sh"], ALL],
  [[".github/workflows/ci.yml"], ALL],
  [[".github/workflows/release.yml"], []],
  [["commitlint.config.mjs"], []],
  [[".github/cockpit-history-tip"], []],
  [[".github/ISSUE_TEMPLATE/bug.yml"], []],
  [[".github/ISSUE_TEMPLATE/config.yml"], []],
  [["tools/src/dev/doctor.ts"], ["native"]],
  [["tools/src/dev/e2e.ts"], ["phux"]],
  [["tools/src/dev/lease.ts"], []],
  [["tools/src/dev/lease.test.ts"], []],
  [["tools/src/dev/prune.ts"], []],
  [["tools/src/dev/test-report.ts"], []],
  [["just/gates.just"], ["phux"]],
  [["justfile"], []],
  [[".beads/issues.jsonl"], []],
  [[".beads/config.yaml"], []],
  [["film/interval/make.py", "film/interval/ridges.cpp"], []],
  [["tools/src/docs/check.ts"], []],
  [["brand.config.json", "brand.lock.json"], []],
  [["tools/src/brand/brand.ts", "tools/src/brand/zip.ts"], []],
  [[".github/workflows/ffi-xcframework.yml"], []],
  [[".github/actions/setup-rust-lane/action.yml"], ["phux"]],
  [[".github/actions/setup-web-cache/action.yml"], ["web"]],
  [[".github/actions/rune-host/action.yml"], ["rune"]],
  [[".github/actions/setup-bun/action.yml"], ALL],
  [[".github/actions/setup-jdix/action.yml"], ["integrations"]],
  [[".cargo/config.toml"], ["phux", "web", "native", "rune"]],
  [["tools/src/lib/git.ts"], ["web"]],
  [["tools/src/routing/routes.ts"], []],
  [["clients/rune/src/main.rs"], ["rune"]],
  [["crates/phux-design/tokens/src/house.json"], ["phux", "web", "rune"]],
  [["tools/src/design/tokens.ts"], []],
  [["clients/rune/scripts/notices.ts"], ["rune"]],
  [["clients/rune/packaging/AppIcon.png"], ["rune"]],
  [["brand.lock.json", "clients/rune/packaging/AppIcon.png"], ["rune"]],
  [
    ["clients/rune/src/main.rs", "crates/phux-mcp/src/lib.rs"],
    ["phux", "rune"],
  ],
  [["clients/rune/README.md"], []],
  [["just/rune.just"], ["rune"]],
  [[".github/workflows/rune-build.yml"], ["rune"]],
  [[".github/workflows/rune-macos.yml"], ["rune"]],
  [[".github/workflows/rune-client.yml"], []],
  [["crates/phux-client-runtime/src/lib.rs"], ["phux", "web", "rune"]],
  [["docs/development.md", "tools/src/dev/doctor.ts"], ["native"]],
  [["docs/development.md", "clients/phux-web/src/lib.rs"], ["web"]],
])("%p routes to %p", (paths, wanted) => {
  expect(lanes(paths)).toEqual(SURFACES.filter((surface) => wanted.includes(surface)));
});

test("brace alternatives stay within one path segment", () => {
  expect(routes().filter(([pattern]) => /\{[^}]*\//.test(pattern))).toEqual([]);
});

test("every workspace crate's library runs the root lane, not native setup, and its rdeps", () => {
  for (const { dir, name } of workspaceMembers()) {
    const result = classifier.classify([`${dir}/src/lib.rs`]);
    expect([dir, result.needed.has("phux"), result.needed.has("native")]).toEqual([
      dir,
      true,
      false,
    ]);
    expect(result.testFilterset).toBe(`rdeps(=${name})`);
  }
});

test("the unit plan narrows to the integration test a diff touches", () => {
  const plan = (paths: string[]) => {
    const { unitMode, unitTargets, e2eNeeded } = classifier.classify(paths);
    return [unitMode, unitTargets, e2eNeeded];
  };
  expect(plan(["crates/phux-server/tests/hub_relay_federation.rs"])).toEqual([
    "narrow",
    "phux-server:hub_relay_federation",
    false,
  ]);
  // A gated target names its required features.
  expect(plan(["crates/phux-server/tests/stress/stress_churn.rs"])[1]).toBe(
    "phux-server:stress:stress",
  );
  expect(plan(["crates/phux/tests/recording_e2e/rec_e2e.rs"])).toEqual([
    "narrow",
    "phux:recording_e2e",
    true,
  ]);
  expect(plan(["crates/phux-server/tests/perf/main.rs"])).toEqual([
    "narrow",
    "phux-server:perf:measure",
    true,
  ]);
  for (const shared of [
    "crates/phux/tests/common/mod.rs",
    "crates/phux-server/tests/fixtures/upgrade-blob/0001.json",
  ]) {
    expect(plan([shared])).toEqual(["workspace", "", true]);
  }
  expect(plan(["crates/phux-server/src/lib.rs"])).toEqual(["rdeps", "", true]);
  expect(plan(["Cargo.toml"])).toEqual(["workspace", "", true]);
  expect(plan(["docs/development.md"])).toEqual(["skip", "", false]);
  expect(plan([])).toEqual(["workspace", "", true]);
});

test("docs_only holds only for documentation no build reads", () => {
  expectField("docsOnly", [
    [["docs/development.md", "clients/rune/README.md"], true],
    [["docs/install.md", "docs/README.md"], true],
    [["README.md"], false],
    [["docs/development.md", "docs/spec/wire-schema.json"], false],
    [["docs/plugins.md"], true],
    [["docs/reference/cli.md"], false],
    [["docs/reference/app-keys.md"], false],
    [["docs/getting-started.md"], false],
    [["docs/agent-reference.md"], false],
    [["docs/consumers/agents.md"], true],
    [["CHANGELOG.md"], false],
    [[".agents/skills/using-phux/SKILL.md"], false],
    [[".agents/skills/using-phux-tools/SKILL.md"], false],
    [["distros/starter/starter.toml"], false],
    [["integrations/muse/SKILL.md"], false],
    [[".github/workflows/ci.yml"], false],
    [[], false],
  ]);
});

test("docs a crate reads leave the docs-only path", () => {
  // A quoted docs/ path in Rust source is a fixture or an embedded input.
  const literal = /"(?:\.\.\/)*(docs\/[^"\s{}]+)"/g;
  const scopes: [glob: string, surface: Surface][] = [
    [":(glob)crates/**/*.rs", "phux"],
    [":(glob)clients/rune/**/*.rs", "rune"],
  ];
  for (const [glob, surface] of scopes) {
    const read = new Set<string>();
    // Git's fixed-string scan skips ignored build output and avoids opening
    // every Rust file a second time in the JS process.
    const candidates = git([
      "grep",
      "--threads=2",
      "--untracked",
      "-l",
      "-z",
      "-F",
      "docs/",
      "--",
      glob,
    ]);
    for (const source of candidates.split("\0").filter(Boolean)) {
      for (const match of readFileSync(join(ROOT, source), "utf8").matchAll(literal)) {
        const path = match[1] ?? "";
        if (statSync(join(ROOT, path), { throwIfNoEntry: false }))
          read.add(path.replace(/\/$/, ""));
      }
    }
    expect([glob, read.size > 0]).toEqual([glob, true]);
    for (const path of read) {
      const probe = statSync(join(ROOT, path)).isFile() ? path : `${path}/probe`;
      const result = classifier.classify([probe]);
      expect([probe, result.docsOnly, result.needed.has(surface)]).toEqual([probe, false, true]);
    }
  }
});

test("the rdeps filterset is exact for crate diffs and fails safe otherwise", () => {
  expectField("testFilterset", [
    [[], ""],
    [["docs/development.md"], ""],
    [["Cargo.toml"], ""],
    [[".agents/skills/using-phux/SKILL.md"], ""],
    [["new-product/source.xyz"], ""],
    [["crates/phux-tui/src/lib.rs", "docs/development.md"], "rdeps(=phux-tui)"],
    [
      ["crates/phux-protocol/src/lib.rs", "crates/phux-tui/src/lib.rs"],
      "rdeps(=phux-protocol) + rdeps(=phux-tui)",
    ],
    [["crates/phux-protocol/src/lib.rs", "Cargo.lock"], ""],
  ]);
});

test("Rune file inputs outside its tree run the Rune lane", () => {
  // include_str!/include_bytes! and #[path] reach past the Cargo graph.
  const literal = /(?:include_(?:str|bytes)!\(\s*|#\[path\s*=\s*)"([^"]+)"/g;
  const inputs = new Set<string>();
  for (const directory of ["src", "tests", "examples", "benches"]) {
    const base = join(ROOT, "clients/rune", directory);
    if (!statSync(base, { throwIfNoEntry: false })) continue;
    for (const source of rustSources(base)) {
      for (const match of readFileSync(source, "utf8").matchAll(literal)) {
        const target = relative(ROOT, resolve(dirname(source), match[1] ?? ""));
        if (!target.startsWith("clients/rune/")) inputs.add(target);
      }
    }
  }
  for (const path of inputs) expect([path, lanes([path]).includes("rune")]).toEqual([path, true]);
});

test("content republishes on docs, installers and product skills only", () => {
  expectField("contentNeeded", [
    [[], true],
    [["docs/SETUP.md"], true],
    [["scripts/install.sh"], true],
    [["scripts/install-desktop.sh"], true],
    [["scripts/preview-2.sh"], true],
    [[".agents/skills/using-phux/SKILL.md"], true],
    [["packaging/skills/package/package.json"], true],
    [["packaging/skills/allowlist"], true],
    [["packaging/skills/export.sh"], true],
    [["packaging/skills/test-export.sh"], false],
    [["clients/phux-web/assets/phux-tokens.css"], true],
    [["crates/phux-design/tokens/src/vocabulary.json"], true],
    [["crates/phux/src/main.rs"], false],
    [["README.md"], false],
  ]);
});

test("outputs name every classification field once", () => {
  const outputs = Object.keys(toOutputs(classifier.classify([])));
  expect(outputs).toContain("mobile_ffi_needed");
  expect(new Set(outputs).size).toBe(outputs.length);
});

test("UniFFI qualification skips only known unrelated crate inputs", () => {
  expectField("uniffiNeeded", [
    [[], true],
    [["crates/phux-client-ffi/src/lib.rs"], true],
    [["crates/phux-client-ffi/examples/rig_seed.rs"], true],
    [["crates/phux-core/src/lib.rs"], true],
    [["crates/phux-server/src/lib.rs"], true],
    [["crates/phux-testkit/src/lib.rs"], true],
    [["crates/phux-dial/src/lib.rs"], true],
    [["crates/phux-mcp/src/lib.rs"], false],
    [["crates/phux-tui/src/lib.rs", "docs/development.md"], false],
    [["crates/phux-tui/src/lib.rs", "crates/phux-core/src/lib.rs"], true],
    [["crates/phux-mcp/src/lib.rs", "Cargo.lock"], true],
    [["crates/phux-mcp/src/lib.rs", "new-product/source.xyz"], true],
    [["crates/new-crate/src/lib.rs"], true],
    [["Cargo.toml"], true],
    [[".github/workflows/ci.yml"], true],
    [["docs/development.md"], false],
  ]);
});

test("the instruction-count guard runs on the crates its scenarios measure", () => {
  expectField("perfIcountNeeded", [
    [["crates/phux-vt/src/render_pool.rs"], true],
    [["crates/phux-vt/src/snapshot.rs"], true],
    [["crates/phux-protocol/src/lib.rs"], true],
    [["crates/phux-client-core/src/lib.rs"], true],
    [["crates/phux-tui/src/lib.rs"], false],
    [["docs/development.md"], false],
  ]);
});

test("the mobile FFI artifacts rebuild on their crate closure only", () => {
  expectField("mobileFfiNeeded", [
    [[], true],
    [["crates/phux-client-ffi/src/lib.rs"], true],
    // Reached through phux-client-ffi's dependencies, not listed anywhere.
    [["crates/phux-core/src/lib.rs"], true],
    [["crates/phux-config-core/src/lib.rs"], true],
    [["crates/phux-dial/src/lib.rs"], true],
    [["packaging/build-mobile-ffi-android.sh"], true],
    [["packaging/build-mobile-ffi-common.sh"], true],
    [[".github/workflows/ffi-xcframework.yml"], true],
    // The design tokens: the solver crate and the generator of design/.
    [["crates/phux-design/tokens/src/house.json"], true],
    [["tools/src/design/emit/swift.ts"], true],
    [["crates/phux-tui/src/lib.rs"], false],
    [["clients/rune/src/main.rs"], false],
    [["new-product/source.xyz"], false],
  ]);
});
