// Keep cold packaging and the complete calibrated advisory on separate clocks.
import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";
import { str } from "../lib/value.ts";
import { action, job, jobs, needs, run, steps, uses, workflow } from "../policy/workflows.ts";

const ADVISORY = "Motion gate frame budget (advisory)";
const SCRIPT = `out="$RUNNER_TEMP/motion-gate"
status=0
MOTION_GATE_OUT="$out" MOTION_GATE_TIMES=strict \\
  cargo test --locked --profile motion-budget --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || status=$?
grep -v '  phone/' "$out.times" | sort -k 12 || true
exit $status
`;

test("the complete optimized advisory runs once, independently, with its original contract", () => {
  const build = workflow("rune-build.yml");
  const host = job(build, "macos");
  const motion = job(build, "macos-motion");
  expect(motion["name"]).toBe("macos-motion-budget");
  expect(motion["runs-on"]).toBe(host["runs-on"]);
  expect(motion["timeout-minutes"]).toBe(60);
  expect(host["timeout-minutes"]).toBe(90);
  expect(motion["if"]).toBe(host["if"]);
  expect(motion["continue-on-error"]).toBeUndefined();
  expect(motion["env"]).toBeUndefined();
  expect(needs(motion)).toEqual([]);
  expect(needs(host)).toEqual([]);
  expect(steps(action("rune-host")).some((step) => run(step).includes("motion-budget"))).toBe(
    false,
  );
  const allPasses = Object.values(jobs(build))
    .flatMap(steps)
    .filter((step) => run(step).includes("--profile motion-budget"));
  expect(allPasses.length).toBe(1);
  const passes = steps(motion).filter((step) => step["name"] === ADVISORY);
  expect(passes.length).toBe(1);
  const [pass] = passes;
  expect(pass).toMatchObject({
    "continue-on-error": true,
    shell: "bash",
    "working-directory": "clients/rune",
    run: SCRIPT,
  });
  expect(pass?.["if"]).toBeUndefined();
  expect(steps(motion).map(uses)).toEqual([
    "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    "./.github/actions/rune-host",
    "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
    "",
  ]);
  expect(steps(motion)[0]?.["with"]).toEqual({ "persist-credentials": false });
  const lint = steps(motion)[1];
  expect(lint?.["with"]).toEqual({ name: "macos-arm64", phase: "lint", qualify: false });
  expect(lint?.["continue-on-error"]).toBeUndefined();
  expect(lint?.["if"]).toBeUndefined();
  expect(steps(host)[1]?.["with"]).toMatchObject({ name: "macos-arm64", phase: "test" });
  // Isolated cache key saved only on main: never competes with rune-macos-arm64.
  expect(steps(motion)[2]?.["with"]).toEqual({
    workspaces: "clients/rune -> target",
    "shared-key": "rune-macos-motion",
    "cache-directories": "!~/.cargo/git",
    "cache-bin": "false",
    "save-if": "${{ github.ref == 'refs/heads/main' }}",
    "cache-on-failure": "false",
  });
  // No signing secrets or publish/upload operations.
  expect(steps(motion).map(run).join("\n")).not.toMatch(/secrets\.|sign-|upload|publish/);
  expect(JSON.stringify(motion)).not.toContain("secrets.");
});

test("motion follows the actual macOS host selection, not qualify or iOS inputs", () => {
  const build = workflow("rune-build.yml");
  const expression = str(job(build, "macos-motion")["if"]) ?? "";
  for (const hosts of ["all", "macos", "linux"]) {
    for (const qualify of [true, false]) {
      for (const ios of [true, false]) {
        const selected: unknown = runInNewContext(expression, { inputs: { hosts, qualify, ios } });
        expect(selected).toBe(hosts !== "linux");
      }
    }
  }
});
