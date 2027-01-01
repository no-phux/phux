import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { parseArgs } from "node:util";
import { formatOutputs, writeOutputs } from "../lib/actions.ts";
import { describe, Failure, UsageError, type Command } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { aggregate, parseResults, writeReceipt } from "./aggregate.ts";
import { Classifier, toOutputs, type Classification } from "./classify.ts";
import { classifyDetection, detect, diffPaths, type Detection } from "./detect.ts";
import { lastGreen } from "./last-green.ts";
import { localCheck } from "./local-check.ts";
import {
  eventHasLabel,
  PERF_BASELINE_LABEL,
  plan,
  planOutputs,
  releasePullRequest,
  reused,
  triggerFor,
  type PathScope,
} from "./plan.ts";
import {
  alreadyValidated,
  alreadyValidatedContent,
  artifactName,
  contentArtifactName,
  type ContentReceipt,
  type Receipt,
} from "./receipt.ts";
import { runeContentHash } from "./content-hash.ts";
import { classifyRuneMacos, releasePush, reusedMacos, runeMacosPlan } from "./rune-macos.ts";

const print = (result: Classification) => console.log(formatOutputs(toOutputs(result)));
const WORKFLOW = ".github/workflows/ci.yml";
const RUNE_MACOS = ".github/workflows/rune-macos.yml";

function perfBaselineLabel(event: string, eventPath: string | undefined): boolean {
  if (event !== "pull_request" || eventPath === undefined) return false;
  try {
    return eventHasLabel(JSON.parse(readFileSync(eventPath, "utf8")), PERF_BASELINE_LABEL);
  } catch (error) {
    console.error(`perf-baseline label unreadable; running icount: ${describe(error)}`);
    return true;
  }
}

function releaseHead(eventPath: string | undefined, repository: string): boolean {
  try {
    return releasePullRequest(JSON.parse(readFileSync(eventPath ?? "", "utf8")), repository);
  } catch (error) {
    console.error(`pull request head unreadable; fast path: ${describe(error)}`);
    return false;
  }
}

function pathScope(detection: Detection): PathScope {
  if (detection.kind === "paths") return { kind: "diff", paths: detection.paths };
  return { kind: detection.kind === "full" ? "full" : "none" };
}

/** What changed, and for a push everything since the last commit that WORKFLOW passed. */
function changes(event: string, repository: string, workflow: string): Detection {
  return detect(event, process.env["GITHUB_EVENT_PATH"], ROOT, (before) => {
    const since = lastGreen(basename(workflow), repository, before);
    console.error(`since ${since ?? "no green commit"}`);
    return since;
  });
}

/** Whether this push itself is a release, and not only one of those since the last green commit. */
const isRelease = (event: string): boolean =>
  releasePush(event, detect(event, process.env["GITHUB_EVENT_PATH"]));

function validatedPush(event: string, repository: string, receipt: Receipt): boolean {
  return (
    event === "push" &&
    repository !== "" &&
    receipt.coverage !== "" &&
    alreadyValidated(receipt, repository)
  );
}

/** The ci job's gate over `toJSON(needs)` in RESULTS; writes RECEIPT on a pass. */
function ciAggregate(): number {
  const env = process.env;
  const text = env["RESULTS"];
  if (text === undefined || text === "") throw new Failure("RESULTS is required");
  const results = parseResults(text);
  if (results === undefined) throw new Failure("RESULTS is not a JSON object of job results");
  const verdict = aggregate({
    results,
    event: env["EVENT_NAME"] ?? "",
    draft: env["DRAFT"] === "true",
  });
  for (const line of verdict.lines) console.log(line);
  if (!verdict.ok) return 1;
  const receipt = env["RECEIPT"];
  if (env["DRAFT"] !== "true" && receipt !== undefined && receipt !== "") {
    writeReceipt(receipt, env["RUNNER_TEMP"] ?? "");
  }
  return 0;
}

export const commands: Record<string, Command> = {
  "ci-aggregate": {
    summary: "The required ci gate: every selected lane passed (RESULTS, EVENT_NAME, DRAFT).",
    help: "Reads toJSON(needs) from RESULTS; on a pass writes RECEIPT to $RUNNER_TEMP/receipt.",
    run: ciAggregate,
  },
  classify: {
    summary: "Route changed paths (one per line on stdin, or a git range) to CI surfaces.",
    usage: "[--since REV [--until REV]]",
    run(args) {
      const { values } = parseArgs({
        args,
        options: { since: { type: "string" }, until: { type: "string", default: "HEAD" } },
      });
      const paths =
        values.since === undefined
          ? readFileSync(0, "utf8").split("\n")
          : diffPaths(values.since, values.until);
      print(new Classifier().classify(paths));
      return 0;
    },
  },
  "ci-plan": {
    summary: "Plan ci.yml for the current event: its lanes, test scope, and receipt.",
    run() {
      const event = process.env["GITHUB_EVENT_NAME"] ?? "";
      const eventPath = process.env["GITHUB_EVENT_PATH"];
      const repository = process.env["GITHUB_REPOSITORY"] ?? "";
      const changed = changes(event, repository, WORKFLOW);
      // A release leaves nothing out, whatever passed before it.
      const detection: Detection = isRelease(event) ? { kind: "full", reason: "release" } : changed;
      // Pull requests gate on their path-scoped Linux lanes only. Apple
      // and the mandatory lanes qualify on the main push
      // (docs/ci.md#native-apple-qualification). A release bot's PR keeps
      // full qualification.
      const release = event === "pull_request" && releaseHead(eventPath, repository);
      const releaseMetadata = release && detection.kind === "release-metadata";
      // Metadata-only release PRs skip Linux Rune rebuilds, matching main push.
      const c = classifyDetection(detection, "skip");
      const scope = pathScope(detection);
      const p = plan(c, triggerFor(event), {
        scope,
        perfBaseline: perfBaselineLabel(event, eventPath),
        pullRequestFast: !release,
      });
      const tree = git(["rev-parse", "HEAD^{tree}"]).trim();
      const receipt: Receipt = { schema: 2, tree, workflow: WORKFLOW, coverage: p.coverage };
      const validated = validatedPush(event, repository, receipt);
      const run = validated ? reused(p) : p;
      const outputs = planOutputs(run, c);
      console.error(
        `${validated ? "Tree already validated; lanes: " : "Lanes: "}${[...run.lanes].join(" ")}`,
      );
      writeOutputs({
        ...outputs,
        release_qualify: release,
        release_metadata: releaseMetadata,
        validated,
        receipt: JSON.stringify(receipt),
        receipt_name: artifactName(receipt),
      });
      return 0;
    },
  },
  "rune-macos-plan": {
    summary: "Plan rune-macos.yml: the iOS legs, and the receipt of what ran.",
    run() {
      const event = process.env["GITHUB_EVENT_NAME"] ?? "";
      const repository = process.env["GITHUB_REPOSITORY"] ?? "";
      const detection = changes(event, repository, RUNE_MACOS);
      const c = classifyRuneMacos(detection);
      const planned = runeMacosPlan(c, event === "pull_request" ? "pull_request" : "push");
      const tree = git(["rev-parse", "HEAD^{tree}"]).trim();
      const receipt: Receipt = {
        schema: 2,
        tree,
        workflow: RUNE_MACOS,
        coverage: planned.coverage,
      };
      const classifier = new Classifier();
      const contentHash =
        planned.coverage !== "" ? runeContentHash("HEAD", ROOT, classifier) : undefined;
      const contentReceipt: ContentReceipt | undefined =
        contentHash !== undefined
          ? {
              schema: 2,
              content_hash: contentHash,
              workflow: RUNE_MACOS,
              coverage: planned.coverage,
            }
          : undefined;
      const treeValidated = validatedPush(event, repository, receipt);
      const contentValidated =
        !treeValidated &&
        detection.kind === "release-metadata" &&
        contentReceipt !== undefined &&
        repository !== "" &&
        event === "push" &&
        alreadyValidatedContent(contentReceipt, repository, (sha) =>
          runeContentHash(sha, ROOT, classifier),
        );
      const validated = treeValidated || contentValidated;
      const run = validated ? reusedMacos(planned) : planned;
      console.error(
        `${treeValidated ? "Tree already validated; " : contentValidated ? "Metadata-only commit reuses qualified Rune content; " : ""}rune-macos: ${run.ios ? "ios" : "skip"}`,
      );
      writeOutputs({
        release_push: isRelease(event),
        ios: run.ios,
        coverage: planned.coverage,
        receipt: JSON.stringify(receipt),
        receipt_name: artifactName(receipt),
        content_receipt: contentReceipt !== undefined ? JSON.stringify(contentReceipt) : "",
        content_receipt_name:
          contentReceipt !== undefined ? contentArtifactName(contentReceipt) : "",
      });
      return 0;
    },
  },
  check: {
    summary: "Run the ci.yml lanes this checkout's changes need, through the same recipes.",
    usage: "[--base REV] [--dry-run | --preflight]",
    help: "REV defaults to origin/main (its merge base with HEAD for routing). Checks committed mergeability before running lanes; uncommitted changes count for routing. Fetch origin first for a current integration check. --preflight checks mergeability only; --dry-run prints the plan only.",
    run(args) {
      const { values } = parseArgs({
        args,
        options: {
          base: { type: "string" },
          "dry-run": { type: "boolean", default: false },
          preflight: { type: "boolean", default: false },
        },
      });
      if (values["dry-run"] && values.preflight) {
        throw new UsageError("choose --dry-run or --preflight");
      }
      return localCheck({
        base: values.base,
        dryRun: values["dry-run"],
        preflightOnly: values.preflight,
      });
    },
  },
};
