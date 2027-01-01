// The parts of a `switch-judge` run in CI as one count, held against those of earlier commits. Each run keeps its count
// as an artifact, so nobody has to keep a list of what is green.
import {
  appendFileSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { api, gh, type Api } from "../lib/github.ts";
import { list, str, strings, table } from "../lib/value.ts";
import { excused, readCliList, type Need } from "./judge.ts";
import { isBelow } from "./past-runs.ts";
import { added, countVerdict, type Count } from "./switch-judge.ts";

/** How blood-judge.yml names the whole count, as artifact. */
const KEPT = "switch-count";
const FILE = "switch-count.json";
/** A job of its own has it. */
const NOT_IN_CI: readonly Need[] = ["Claude Code"];
/** Each holds all that was green before it, so more than one is only for branches that were merged. */
const MOST = 10;

/** The artifacts with a count of a commit below this one, the newest first. */
export function countsBelow(
  repo: string,
  from: Api = api,
  below: (sha: string) => boolean = isBelow,
): readonly number[] {
  const said = table(from.json(`repos/${repo}/actions/artifacts?name=${KEPT}&per_page=100`));
  return list(said["artifacts"])
    .map(table)
    .filter((one) => one["expired"] !== true)
    .toSorted((a, b) => Number(b["id"]) - Number(a["id"]))
    .filter((one) => below(str(table(one["workflow_run"])["head_sha"]) ?? ""))
    .slice(0, MOST)
    .map((one) => Number(table(one["workflow_run"])["id"]));
}

function greenBefore(repo: string): ReadonlySet<string> {
  const folder = mkdtempSync(join(tmpdir(), "phux-counts-"));
  try {
    return new Set(
      [...new Set(countsBelow(repo))].flatMap((run) => {
        const at = join(folder, String(run));
        gh(["run", "download", String(run), "-R", repo, "-n", KEPT, "-D", at]);
        return strings(table(JSON.parse(readFileSync(join(at, FILE), "utf8")))["ever"]);
      }),
    );
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/**
 * Add the counts in `folder`, say what they come to, and leave the whole there for the next run. With `repo` they are
 * held against those of earlier commits.
 */
export function countSwitch(folder: string, repo: string | undefined): number {
  const files = readdirSync(folder, { recursive: true, encoding: "utf8" }).filter(
    (name) => name.endsWith(".json") && !name.endsWith(FILE),
  );
  if (files.length === 0) throw new Failure(`there is no count in ${folder}`);
  const parts = files.map((name) => JSON.parse(readFileSync(join(folder, name), "utf8")) as Count);
  const before = repo === undefined ? undefined : greenBefore(repo);
  const all = added(parts, before ?? []);
  const { lines, code } = countVerdict(all, before, excused(readCliList().alone, true, NOT_IN_CI));
  const text = `${lines.join("\n")}\n`;
  console.log(text);
  const summary = process.env["GITHUB_STEP_SUMMARY"];
  if (summary !== undefined) appendFileSync(summary, text);
  writeFileSync(join(folder, FILE), JSON.stringify(all));
  return code;
}
