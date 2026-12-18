// Read-only: a release title, the working tree, and a green controller run
// are not evidence that an updater serves a particular commit.
import { parseArgs } from "node:util";
import { type Command, Failure, UsageError, describe } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { gh } from "../lib/github.ts";
import { table } from "../lib/value.ts";
import { CHANNELS, DIGEST, PROTOCOL, SHA, TARGETS, VERSION, valid } from "./manifest.ts";

const RUNE_VERSION =
  /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-alpha\.(0|[1-9][0-9]*))?$/;
const feeds = [...CHANNELS, "rune"] as const;
type Feed = (typeof feeds)[number];

export interface BuildRow {
  name: string;
  version: string;
  sha: string;
  protocol?: string;
}

function checkAssets(value: unknown, desktop: boolean): void {
  const assets = table(value);
  for (const target of TARGETS) {
    const asset = table(assets[target]);
    valid(DIGEST, asset["sha256"], `${target} digest`);
    const size = asset["size"];
    if (desktop && (typeof size !== "number" || !Number.isSafeInteger(size) || size <= 0)) {
      throw new Failure(`invalid ${target} archive size`);
    }
  }
}

export function feedRow(feed: Feed, value: unknown): BuildRow {
  const doc = table(value);
  const desktop = feed === "rune";
  if (doc[desktop ? "schema" : "schema_version"] !== 1)
    throw new Failure(`unsupported ${feed} schema`);
  if (!desktop && doc["channel"] !== feed) throw new Failure(`wrong ${feed} channel`);
  const entry = desktop ? doc : table(table(doc["products"])["phux"]);
  const version = valid(desktop ? RUNE_VERSION : VERSION, entry["version"], `${feed} version`);
  const sha = valid(SHA, entry["sha"], `${feed} commit`);
  const protocol = valid(PROTOCOL, entry["protocol"], `${feed} protocol`);
  checkAssets(entry[desktop ? "targets" : "artifacts"], desktop);
  const name = desktop ? "Rune desktop" : `CLI/server ${feed}`;
  return { name, version, sha, protocol };
}

/** Never mistake a missing or shallow object for evidence of exclusion. */
export function contains(commit: string, sha: string, run = git): string {
  try {
    if (run(["merge-base", commit, sha]).trim() === commit) return "yes";
    if (run(["rev-parse", "--is-shallow-repository"]).trim() === "false") return "no";
  } catch {
    // The feed can advance before this checkout fetches its object.
  }
  return "unknown";
}

function published(feed: Feed): BuildRow {
  const raw = gh(
    ["release", "download", "channels", "-R", "no-phux/phux", "-p", `${feed}.json`, "-O", "-"],
    30000,
  );
  return feedRow(feed, JSON.parse(raw));
}

/** Read both pins from the *tag*, never from the mobile default branch. */
export function mobileRows(request = gh): BuildRow[] {
  const repo = "no-phux/phux-mobile";
  const release = request(
    [
      "release",
      "list",
      "-R",
      repo,
      "--exclude-drafts",
      "-L",
      "1",
      "--json",
      "tagName",
      "--jq",
      ".[0].tagName",
    ],
    30000,
  ).trim();
  const version = release.slice(1);
  if (!release.startsWith("v") || !VERSION.test(version))
    throw new Failure("no mobile release tag");
  const pins = [
    ["iOS", "IOS_PHUX_REV"],
    ["Android", "PHUX_REV"],
  ] as const;
  return pins.map(([platform, pin]) => {
    const sha = request(
      [
        "api",
        `repos/${repo}/contents/${pin}?ref=${release}`,
        "-H",
        "Accept: application/vnd.github.raw+json",
      ],
      30000,
    ).trim();
    if (!SHA.test(sha)) throw new Failure(`invalid ${platform} source pin`);
    return { name: `${platform} tag pin`, version, sha };
  });
}

function printRow(row: BuildRow, commit: string | undefined): boolean {
  const membership = commit ? contains(commit, row.sha) : undefined;
  const wire = row.protocol ? `wire ${row.protocol}` : "        ";
  const verdict = membership ? `  ${membership}` : "";
  console.log(
    `${row.name.padEnd(19)} ${row.version.padEnd(16)} ${row.sha.slice(0, 12)}  ${wire}${verdict}`.trimEnd(),
  );
  return membership !== "unknown";
}

export const releaseStatus: Command = {
  summary: "Show live CLI and Rune update feeds, optionally testing whether they contain a commit.",
  usage: "[--mobile] [REV]",
  help: "Requires gh. --mobile also reads private mobile tag pins, not store rollout. Read-only; never fetches Git objects or installs anything.",
  run(args) {
    const { values, positionals } = parseArgs({
      args,
      options: { mobile: { type: "boolean" } },
      allowPositionals: true,
    });
    if (positionals.length > 1) throw new UsageError("expected at most one revision");
    const [rev] = positionals;
    const commit =
      rev === undefined
        ? undefined
        : git(["rev-parse", "--verify", "--end-of-options", `${rev}^{commit}`]).trim();
    console.log(
      `Updater feeds       Version          Source        Protocol${commit ? `  Contains ${commit.slice(0, 12)}?` : ""}`,
    );
    const sources = feeds.map((feed) => ({ name: feed, read: () => [published(feed)] }));
    const rows = values.mobile ? [...sources, { name: "mobile", read: mobileRows }] : sources;
    let complete = true;
    for (const source of rows) {
      try {
        for (const row of source.read()) {
          if (!printRow(row, commit)) complete = false;
        }
      } catch (error) {
        console.error(`${source.name}: unavailable: ${describe(error)}`);
        complete = false;
      }
    }
    if (values.mobile) console.log("Mobile pins show source, not TestFlight or Play availability.");
    if (!complete)
      console.error(
        "Incomplete report. Check gh access and fetch missing commits for unknown ancestry.",
      );
    return complete ? 0 : 1;
  },
};
