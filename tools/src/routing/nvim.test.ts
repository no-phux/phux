import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { Classifier } from "./classify.ts";
import { job, run, steps, workflow } from "../policy/workflows.ts";

const classifier = new Classifier();

test("standalone Neovim sources, tests and recipe select the ordinary native lane", () => {
  for (const path of [
    "plugins/nvim/Cargo.lock",
    "plugins/nvim/src/windows.lua",
    "plugins/nvim/tests/check.sh",
    "plugins/nvim/build.py",
    "just/test.just",
  ]) {
    expect(classifier.classify([path]).needed.has("native")).toBe(true);
  }
});

test("ordinary native CI provisions checksummed supported Neovim and runs the real gate", () => {
  const commands = steps(job(workflow("ci.yml"), "native"))
    .map(run)
    .join("\n");
  expect(commands).toContain("neovim/releases/download/v0.12.6/");
  expect(commands).toContain("474430d53e6264f6d6dd18db42d6dc9df3a1b56ca9e88a325bbf860e1a811d87");
  expect(commands).toContain("sha256sum --check");
  expect(commands).toContain(
    'bash plugins/nvim/tests/check.sh "${CARGO_TARGET_DIR:-target}/debug/phux"',
  );
  // Without it no client attaches, and the keys that the test types reach nothing.
  expect(commands).toContain('PHUX_BLOOD_TUI="$GHOSTTY_DIR/bin/bphux"');
  const gate = readFileSync(repoPath("plugins/nvim/tests/check.sh"), "utf8");
  for (const proof of [
    "cargo test --locked",
    "build_test.py",
    "build.py",
    "fence.py",
    "e2e.sh",
    "lifecycle.py",
    "attached.py",
  ]) {
    expect(gate).toContain(proof);
  }
  expect(gate).not.toContain("|| true");
});
