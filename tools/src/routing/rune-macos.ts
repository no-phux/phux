// Which macOS legs one rune-macos.yml run launches.
//
// ci.yml's Rune lane is Linux-only. A pull request reports a cheap passing
// check. Every other selected run executes BOTH Apple legs.
import { ROOT_TRAIN } from "../cargo/release-orchestration.ts";
import type { Classification } from "./classify.ts";
import { classifyDetection, NO_LANES, type Detection } from "./detect.ts";

const CI_WORKFLOW = ".github/workflows/ci.yml";

/**
 * An Apple run does not execute ci.yml, so a change of that file alone needs
 * none. A genuinely empty diff still fails closed in classifyDetection.
 */
export function classifyRuneMacos(detection: Detection): Classification {
  if (detection.kind !== "paths" || !detection.paths.includes(CI_WORKFLOW)) {
    return classifyDetection(detection, "qualify-rune");
  }
  const paths = detection.paths.filter((path) => path !== CI_WORKFLOW);
  if (paths.length === 0) return NO_LANES;
  return classifyDetection({ kind: "paths", paths }, "qualify-rune");
}

/** Scheduling only. Never reuse proof or skip a leg based on this signal. */
export function releasePush(event: string, diff: Detection): boolean {
  if (event !== "push") return false;
  if (diff.kind !== "paths") return diff.kind === "release-metadata";
  return (
    diff.paths.includes(ROOT_TRAIN.manifest) ||
    (diff.paths.includes("clients/rune/Cargo.toml") &&
      diff.paths.includes("clients/rune/RELEASE_NOTES.md"))
  );
}

export type RuneEvent = "pull_request" | "push";

export interface RuneMacosPlan {
  /** Launch the macOS build leg. Never for a pull request. */
  readonly macos: boolean;
  /** Launch the iOS simulator leg. Never for a pull request. */
  readonly ios: boolean;
  /**
   * Legs this run actually executes. A pull request is empty, so its receipt
   * cannot stand in for a main push.
   */
  readonly coverage: string;
}

export function runeMacosPlan(c: Classification, event: RuneEvent): RuneMacosPlan {
  if (event === "pull_request") return { macos: false, ios: false, coverage: "" };
  const macos = c.needed.has("rune");
  return {
    macos,
    ios: macos,
    coverage: macos ? "macos,rune_ios" : "",
  };
}

/** A push that already has a matching receipt launches nothing. Coverage stays. */
export function reusedMacos(p: RuneMacosPlan): RuneMacosPlan {
  return { ...p, macos: false, ios: false };
}
