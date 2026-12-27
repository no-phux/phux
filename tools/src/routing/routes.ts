// The CI routing table: which lanes a changed path can affect. Patterns are
// globs (`*` stays within a directory, `**` crosses them) and additive: a path
// collects the surfaces of every pattern it matches. A path matched by none
// requests every lane, so an unknown input fails closed. Keep `/` out of
// `{a,b}` alternatives: Bun.Glob mismatches some of them.
import { pathClosure, type BuildRoot } from "../lib/cargo.ts";
import { ROOT } from "../lib/repo.ts";

export const SURFACES = ["phux", "web", "integrations", "native", "rune"] as const;
export type Surface = (typeof SURFACES)[number];
export type Route = readonly [pattern: string, surfaces: readonly Surface[]];

const SHARED: Surface[] = ["phux", "web", "native"];

/**
 * Documentation that code or a guard reads: Rust tests byte-compare the spec,
 * generated reference, agent guide and recorded casts; the guards read
 * the root changelog. These leave the docs-only fast path.
 */
const DOC_INPUTS: Record<string, Surface[]> = {
  // README, the wire schemas and the config and plugin schemas are Rust inputs.
  "README.md": ["phux"],
  "docs/spec/wire-schema{,-2}.json": ["phux"],
  "docs/spec/{config,plugin}.schema.json": ["phux"],
  "docs/{reference,assets}/**": ["phux"],
  // Rune's app-keys reference tests compare app-keys.md and check the
  // desktop shortcuts taught in getting-started.md.
  "docs/reference/app-keys.md": ["rune"],
  "docs/getting-started.md": ["rune"],
  "docs/agent-reference.md": ["phux"],
  // examples_e2e runs this page's automation example.
  "docs/scripting.md": ["phux"],
  // client_contract.rs checks this page's JSON examples.
  "docs/building.md": ["phux"],
  // phux-creator-kit plays its conversation.
  "docs/creators.md": ["phux"],
  // phux-server checks its number of ids.
  "docs/creator-jobs.md": ["phux"],
  "CHANGELOG.md": [],
};

/** Shipped agent skills are product inputs, not documentation. */
const PRODUCT_PROSE = [
  ".agents/skills/{using-phux,using-phux-mcp,using-phux-tools}/**",
  "integrations/*/skills/**",
  "integrations/muse/SKILL.md",
];

const ROUTES: Record<string, Surface[]> = {
  // Distro layers and manifests are exercised by native config tests.
  "distros/**": ["phux"],
  // First-party plugins and runnable CLI examples are native test inputs.
  "plugins/**": ["phux"],
  // Standalone workspace: native CI runs its real Neovim/two-TUI gate.
  "plugins/nvim/**": ["phux", "native"],
  "examples/**": ["phux"],
  // Rune's plugin UI tests load the agent board example as shipped.
  "examples/plugins/agent-board/**": ["rune"],
  // Workflow infrastructure is compile-free (guards only), except ci.yml and
  // shared actions: route each action to the lanes that actually consume it.
  ".github/workflows/*.{yml,yaml}": [],
  ".github/{actionlint.yaml,dependabot.yml}": [],
  // Commit-message policy is enforced by commitlint, not product builds.
  "commitlint.config.mjs": [],
  ".github/cockpit-history-tip": [],
  // Issue forms are GitHub metadata, not a product input.
  ".github/ISSUE_TEMPLATE/**": [],
  ".github/workflows/ci.yml": [...SURFACES],
  // The Rune lane ships this engine. blood.yml and build-cli.yml use it too.
  ".github/actions/blood-engine/**": ["rune"],
  ".github/actions/setup-rust-lane/**": ["phux"],
  ".github/actions/setup-web-cache/**": ["web"],
  ".github/actions/rune-host/**": ["rune"],
  // The Rune tag and release-train jobs build the xtask with it.
  ".github/actions/rune-xtask/**": ["rune"],
  // Also used by release workflows outside the lane model.
  ".github/actions/setup-bun/**": [...SURFACES],
  ".github/actions/setup-jdix/**": ["integrations"],
  "packaging/setup-linux-release-userspace.sh": [],
  // The separate Windows WSL workflow exercises PowerShell and real WSL;
  // these distribution scripts do not change the Unix Rust build.
  "scripts/install-windows.ps1": [],
  "install/{test-install-windows,test-windows-wsl}.ps1": [],
  "install/test-windows-mcp.ts": [],
  "install/test-windows-terminal.py": [],
  // Standalone install tests own these entrypoints. The installers and their
  // other inputs still request every lane.
  "install/{test,smoke}.sh": [],
  // Tools code runs in the lanes whose builds import it.
  "tools/**": [],
  // Passive maintainer task exports/configuration are not product inputs.
  ".beads/**": [],
  // Films about phux. Nothing builds or ships them.
  "film/**": [],
  "tools/{main.ts,package.json}": ["web"],
  "tools/src/lib/**": ["web"],
  // The native and Rune lanes provision through these commands.
  "tools/main.ts": ["native", "rune"],
  "tools/src/lib/{command,output,process,repo,value}.ts": ["native", "rune"],
  "tools/src/web/**": ["web"],
  "tools/src/integrations/**": ["integrations"],
  // Every integration package's gates script runs the npm audit gate.
  "tools/src/policy/npm-audit-*": ["integrations"],
  "tools/src/policy/{lint-debt*,rust-production.ts}": ["phux"],
  "tools/src/cargo/build-features.ts": ["phux"],
  ".agents/skills/{using-phux,using-phux-mcp}/**": ["phux"],
  ".agents/skills/using-phux-tools/**": ["integrations"],
  ".agents/lib/**": ["integrations"],
  "clients/phux-web/**": ["web"],
  // The Rune client has its own workspace, lock and lane (rune-build.yml).
  "clients/rune/**": ["rune"],
  ".github/workflows/rune-build.yml": ["rune"],
  ".github/workflows/rune-macos.yml": ["rune"],
  "just/rune.just": ["rune"],
  // What that lane packages and qualifies with, outside its tree.
  "packaging/check-binary-portability.sh": ["rune"],
  "{integrations,.claude-plugin,.grok-plugin}/**": ["integrations"],
  ".release-please-manifest.json": ["integrations"],
  "just/web.just": ["web"],
  // Root crates reach the web and Rune lanes only through Cargo (see
  // LANE_BUILDS).
  "crates/**": ["phux"],
  // The integration runtime's wire test reads the MCP contract goldens.
  "crates/phux-mcp/tests/golden/**": ["integrations"],
  "crates/**/{Cargo.toml,Cargo.lock,build.rs,*.ld,*.lds,*.c,*.h}": ["native"],
  // Golden release manifests are include_str! inputs of the updaters' tests.
  "packaging/release-manifest/**": ["phux"],
  // Path crates inherit `workspace = true` keys from the root manifest, and
  // the Rune build reads the root toolchain and Cargo config. Its lock is
  // its own, so the root Cargo.lock stays off the Rune lane.
  "{Cargo.toml,rust-toolchain.toml}": [...SHARED, "rune"],
  ".cargo/**": [...SHARED, "rune"],
  "Cargo.lock": SHARED,
  // setup-bun reads the Bun pin in every lane. The Nix-only bridge follows
  // flake.nix; neither the rustup native setup nor Rune's Apple jobs use Nix.
  "mise.toml": [...SURFACES],
  "flake.{nix,lock}": ["phux", "web", "integrations"],
  "nix/toolchain-pins.nix": ["phux", "web", "integrations"],
  // The native lane; the Rune lane provisions with setup-rust and
  // install-zig too.
  "just/setup.just": ["native"],
  "tools/src/dev/{doctor,mbx-target,setup.test}.ts": ["native"],
  "tools/src/dev/{setup,shell,toolchain}.ts": ["native", "rune"],
  // How the native lane gets libghostty's Zig; the Nix lanes
  // use flake.nix's compiler.
  ".config/zig-toolchain.json": [...SHARED, "rune"],
  // The released phux 1.x that the old client's tests start.
  ".config/old-phux.json": ["phux"],
  // The desktop app links the Blood engine. blood.yml runs everything else on it.
  ".config/blood-toolchain.json": ["rune"],
  "blood/engine/**": ["rune"],
  "tools/src/dev/blood.ts": ["rune"],
  "blood/**": [],
  // The lint lane runs build-features-check against the real graph.
  "just/{gates,test,build}.just": ["phux"],
  "just/test.just": ["phux", "native"],
  "tools/src/dev/e2e.ts": ["phux"],
  // Compile-free recipes, benchmarks and scripts that guards or their own
  // workflows run. Icount is selected separately by PERF_ICOUNT_PATHS.
  // The root justfile is imports and `default`.
  justfile: [],
  "just/{perf,release}.just": [],
  "benchmarks/icount-baseline.json": [],
  "release-please-config.json": [],
  // Brand release plumbing is verified by guards. Changed application artwork
  // still routes through its destination's packaging/build checks.
  "brand.{config,lock}.json": [],
  // The app of the blood channel, which has a build and a proof of its own (desk-build.yml).
  "packaging/blood-desktop/**": [],
  // Release checks the guards and release workflows run.
  "packaging/{build-release-binaries,check-release-version,test-release-cpu-baselines}.sh": [],
  "packaging/skills/**": [],
  "packaging/build-mobile-ffi-android.sh": [],
};

/**
 * What each separately built lane compiles from the Cargo graph. The web lane
 * is the browser workspaces plus the browser harness build: phux-server's
 * `ws_demo_server` example (dev dependencies) and the `phux` binary. Optional
 * dependencies are followed only when their features are enabled.
 */
export const LANE_BUILDS: readonly [Surface, readonly BuildRoot[]][] = [
  [
    "web",
    [
      { dir: "clients/phux-web", dev: true },
      { dir: "crates/phux-server", dev: true },
      { dir: "crates/phux", dev: false },
    ],
  ],
  ["rune", [{ dir: "clients/rune", dev: true }]],
];

/** The routes named above, without the Cargo closure of LANE_BUILDS. */
export function directRoutes(): Route[] {
  return [...Object.entries(DOC_INPUTS), ...Object.entries(ROUTES)];
}

/** Root crates each separately built lane compiles, routed to that lane. */
export function closureRoutes(root = ROOT): Route[] {
  return LANE_BUILDS.flatMap(([lane, builds]) =>
    [...pathClosure(builds, root)]
      .filter((dir) => dir.startsWith("crates/"))
      .map((dir): Route => [`${dir}/**`, [lane]]),
  );
}

export function routes(root = ROOT): Route[] {
  return [...directRoutes(), ...closureRoutes(root)];
}

const GLOBS = new Map<string, Bun.Glob>();

export function matches(path: string, pattern: string): boolean {
  const glob = GLOBS.get(pattern) ?? new Bun.Glob(pattern);
  GLOBS.set(pattern, glob);
  return glob.match(path);
}

export const matchesAny = (path: string, patterns: readonly string[]): boolean =>
  patterns.some((pattern) => matches(path, pattern));

/** Documentation no build reads; product prose and doc inputs are not. */
export function isDoc(path: string): boolean {
  if (matchesAny(path, PRODUCT_PROSE) || matchesAny(path, Object.keys(DOC_INPUTS))) return false;
  return matchesAny(path, ["docs/**", "**/*.md"]);
}
