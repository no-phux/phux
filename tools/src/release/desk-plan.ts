// Whether blood.yml builds the desktop app for a commit: only when something in it has changed since the one
// that the channel offers. Until then that one stays as it is.
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { diffPaths } from "../routing/detect.ts";
import { matchesAny } from "../routing/routes.ts";
import { publishedSha } from "./release-manifest.ts";

const SHA = /^[0-9a-f]{40}$/;
/** What the app is made of, and what packs it. */
const APP = [
  "blood/{desktop,client,ghostty,engine}/**",
  "packaging/blood-desktop/**",
  "packaging/sign-macos-desktop.sh",
  // The icons in panes come from the Rust app's font.
  "clients/rune/assets/fonts/JetBrainsMono*",
  "clients/rune/assets/identity/LICENSE",
  ".config/{blood-toolchain,wgpu-native}.json",
  ".github/workflows/desk-build.yml",
  ".github/actions/{blood-engine,wgpu-native}/**",
  "tools/src/blood/desk*.ts",
  "tools/src/dev/blood*.ts",
];
/** What tries the app is in its folders, and not in the app. */
const PROOF = [
  ".github/workflows/desk-proof.yml",
  "packaging/blood-desktop/{*-proof.sh,proof-*,mac-probe.swift}",
  "tools/src/{blood/desk-{run,page},**/*.test}.ts",
  "**/*_tests.blood",
  "blood/desktop/scripts/**",
];
const TEXT = ["**/*.md"];

/** The first of `paths` that changes the app, or, when `withProof`, how it is tried. */
export function appChange(paths: readonly string[], withProof = false): string | undefined {
  const isProof = (path: string): boolean => matchesAny(path, PROOF);
  return paths.find((path) => {
    if (isProof(path)) return withProof;
    return matchesAny(path, APP) && !matchesAny(path, TEXT);
  });
}

function isBelow(older: string, sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", older, sha], ROOT);
    return true;
  } catch {
    return false;
  }
}

function why(sha: string): string | undefined {
  try {
    const last = publishedSha("blood", "phux-blood");
    if (!SHA.test(last) || !isBelow(last, sha)) return "no earlier app";
    // On BLOOD a new app goes to everybody, so there a changed proof waits for the next one.
    const change = appChange(diffPaths(last, sha), process.env["GITHUB_REF_NAME"] !== "BLOOD");
    if (change === undefined) console.error(`the app of ${last} stays`);
    return change === undefined ? undefined : `${change} changed since ${last}`;
  } catch (error) {
    return `the last app was not found: ${describe(error)}`;
  }
}

/** For blood.yml's `plan`: whether SHA needs an app of its own. */
export function main(sha: string): number {
  if (!SHA.test(sha)) throw new Failure(`not a git SHA: ${sha}`);
  const reason = why(sha);
  if (reason !== undefined) console.error(`the app is built: ${reason}`);
  writeOutputs({ desk: reason !== undefined });
  return 0;
}
