// What counts as a workflow running a recipe of the justfile.
import { expect, test } from "bun:test";
import { str } from "../lib/value.ts";
import { action, job, run, steps, workflow } from "../policy/workflows.ts";
import { executed, RECIPES, runsRecipe } from "./workflow-recipes.fixture.ts";

test("inline Rune recipe parity requires every ordered command and its effective directory", () => {
  const body = RECIPES["rune-lint"] ?? [];
  const check = steps(action("rune-host")).find((step) => step["name"] === "Lint the phone client");
  expect(check).toBeDefined();
  const script = run(check ?? {});
  const cwd = str(check?.["working-directory"]) ?? ".";
  const commands = script.trim().split("\n");
  expect(commands).toHaveLength(7);
  expect(commands).toContain(
    "RUSTDOCFLAGS='-D warnings' cargo doc --locked --lib --no-deps --all-features",
  );
  expect(cwd).toBe("clients/rune");
  const matches = (script: string, directory = cwd) =>
    runsRecipe(["rune-lint"], body, [{ script, cwd: directory }]);
  const actual = executed(job(workflow("rune-build.yml"), "linux-checks"));
  expect(actual).toContainEqual({ script, cwd });
  expect(runsRecipe(["rune-lint"], body, actual)).toBe(true);
  expect(matches(script)).toBe(true);
  expect(matches(script, "./clients/rune/")).toBe(true);
  expect(matches(`cd ./clients/rune/\n${script}`, ".")).toBe(true);
  expect(
    matches(`#!/usr/bin/env bash\nset -euo pipefail\n# check\ncd ${cwd}\n${script}`, "."),
  ).toBe(true);
  for (let index = 0; index < commands.length; index++) {
    expect(matches(commands.filter((_, i) => i !== index).join("\n"))).toBe(false);
  }
  expect(matches(commands.toReversed().join("\n"))).toBe(false);
  expect(matches(`${script}\necho extra`)).toBe(false);
  expect(matches(`${commands[0]}\n# the remaining checks are absent`)).toBe(false);
  for (const directory of [
    ".",
    "clients/phux-web",
    "$RUNE",
    "${{ inputs.directory }}",
    "../clients/rune",
  ]) {
    expect(matches(script, directory)).toBe(false);
  }
  for (const cd of [
    'cd "$RUNE"',
    "cd -P clients/rune",
    "cd clients/rune && true",
    "cd clients/rune/..",
  ]) {
    expect(matches(`${cd}\n${script}`, ".")).toBe(false);
  }
  expect(matches(`${script}\ncd ${cwd}`)).toBe(false);
  expect(matches(`set +e\n${script}`)).toBe(false);
  expect(matches(`#!/usr/bin/env fish\n${script}`)).toBe(false);
  expect(runsRecipe(["rune-lint"], [...body, "echo extra"], [{ script, cwd }])).toBe(false);
  expect(runsRecipe(["rune-lint"], ["cd $RUNE", script], [{ script, cwd }])).toBe(false);
});

test("recipe parity retains job defaults, step overrides and legacy invocation paths", () => {
  const scripts = executed({
    defaults: { run: { "working-directory": "clients/rune" } },
    steps: [{ run: "first" }, { run: "second", "working-directory": "." }],
  });
  expect(scripts).toEqual([
    { script: "first", cwd: "clients/rune" },
    { script: "second", cwd: "." },
  ]);
  expect(
    runsRecipe(["test", "unit"], ["different"], [{ script: "just test unit", cwd: "." }]),
  ).toBe(true);
  expect(runsRecipe(["check"], ["bash check.sh"], [{ script: "bash check.sh", cwd: "." }])).toBe(
    true,
  );
  expect(
    runsRecipe(["check", "arg"], ["bash check.sh"], [{ script: "bash check.sh", cwd: "." }]),
  ).toBe(false);
});

test("recipe parity never inherits job run defaults inside a composite action", () => {
  const body = RECIPES["rune-lint"] ?? [];
  const check = steps(action("rune-host")).find((step) => step["name"] === "Lint the phone client");
  const script = run(check ?? {});
  const lane = {
    defaults: { run: { "working-directory": "clients/rune" } },
    steps: [{ uses: "./.github/actions/rune-host" }],
  };
  const composite = executed(lane, (name) => {
    expect(name).toBe("rune-host");
    return { runs: { steps: [{ run: script }] } };
  });
  expect(composite).toEqual([{ script, cwd: "." }]);
  expect(runsRecipe(["rune-lint"], body, composite)).toBe(false);
  const direct = executed({ ...lane, steps: [{ run: script }] });
  expect(direct).toEqual([{ script, cwd: "clients/rune" }]);
  expect(runsRecipe(["rune-lint"], body, direct)).toBe(true);
  const explicit = executed(lane, () => ({
    runs: { steps: [{ run: script, "working-directory": "clients/rune" }] },
  }));
  expect(explicit).toEqual([{ script, cwd: "clients/rune" }]);
  expect(runsRecipe(["rune-lint"], body, explicit)).toBe(true);
});
