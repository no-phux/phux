// Whether a channel's workflow builds the desktop app for a commit: only when something in it has changed since the one
// that the channel offers. Until then that one stays as it is.
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { isEarlier } from "../lib/git.ts";
import { diffPaths } from "../routing/detect.ts";
import { matchesAny } from "../routing/routes.ts";
import type { CommitChannel } from "./manifest.ts";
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

function why(channel: CommitChannel, sha: string): string | undefined {
  try {
    const last = publishedSha(channel, "phux-blood");
    if (!SHA.test(last) || !isEarlier(last, sha)) return "no earlier app";
    // On main a new app goes to everybody, so there a changed proof waits for the next one.
    const change = appChange(diffPaths(last, sha), process.env["GITHUB_REF_NAME"] !== "main");
    if (change === undefined) console.error(`the app of ${last} stays`);
    return change === undefined ? undefined : `${change} changed since ${last}`;
  } catch (error) {
    return `the last app was not found: ${describe(error)}`;
  }
}

/** For the `plan` of blood.yml and next.yml: whether SHA needs an app of its own. */
export function main(channel: CommitChannel, sha: string): number {
  if (!SHA.test(sha)) throw new Failure(`not a git SHA: ${sha}`);
  const reason = why(channel, sha);
  if (reason !== undefined) console.error(`the app is built: ${reason}`);
  writeOutputs({ desk: reason !== undefined });
  return 0;
}
