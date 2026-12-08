// phux owns the `PHUX_` prefix, and the binary knows every name under it
// (`crates/phux/src/environment/reserved.rs`, rendered into
// `docs/reference/environment.md`). A `PHUX_*` word anywhere in the
// repository is one of those names, or is listed here as something that is
// not a variable of a phux process.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath, ROOT } from "../lib/repo.ts";

const REFERENCE = "docs/reference/environment.md";
const WORD = /(?<![A-Za-z0-9_])PHUX_[A-Z0-9_]*/g;

/** `PHUX_*` words that are not environment variables of a phux process. */
const NOT_VARIABLES: Record<string, string[]> = {
  "constants and identifiers in source": [
    "PHUX_CAPTURE",
    "PHUX_CONTEXT_CUSTOM_TYPE",
    "PHUX_CONTEXT_VERSION",
    "PHUX_EXE",
    "PHUX_LOCATE_ROOT",
    "PHUX_MAIL_CUSTOM_TYPE",
    "PHUX_NAMED_TARGETS_ENTRY",
    "PHUX_NAMED_TARGETS_VERSION",
    "PHUX_PI_PACKAGE_NAME",
    "PHUX_TARGET_ENTRY",
    "PHUX_TARGET_NAME_PATTERN",
    "PHUX_TARGET_VERSION",
    "PHUX_TRUNCATION_NOTICE",
    "PHUX_WS_BEARER_PREFIX",
    "PHUX_WS_PROTOCOL",
  ],
  "markers a test prints and looks for": [
    "PHUX_CONSOLE_RESTORED",
    "PHUX_FLEET_OK",
    "PHUX_HOLD",
    "PHUX_INJECTION",
    "PHUX_MODES_RESTORED",
    "PHUX_PI_SMOKE_OK",
    "PHUX_PROFILE_MARKER_FOUND",
    "PHUX_RESULT_END",
    "PHUX_TOUCH",
    "PHUX_WEB_OK",
  ],
  "shell variables local to an install test": [
    "PHUX_CALLS",
    "PHUX_COMPLETION_SAYS",
    "PHUX_EXIT",
    "PHUX_STATUS",
    "PHUX_UPGRADE_EXIT",
  ],
  "names a test invents, several of them to stand for an unknown variable": [
    "PHUX_CONVERSATION_TEST_CONFIG",
    "PHUX_CONVERSATION_TEST_RECORD",
    "PHUX_FAKE",
    "PHUX_FUTURE_PRIVATE_KEY",
    "PHUX_KEYS",
    "PHUX_LAUNCH_FAIL",
    "PHUX_MISSION_TEST_DIR",
    "PHUX_OPS_KEY",
    "PHUX_OTHER",
    "PHUX_PDEATHSIG_PID1",
    "PHUX_PRIVATE",
    "PHUX_SESSION_ID",
    "PHUX_RUNE_FILE_SIZE_CHILD",
    "PHUX_SOCKT",
    "PHUX_SOMETHING_ADDED_LATER",
    "PHUX_SOMETHING_NEW",
    "PHUX_THING",
    "PHUX__SESSION_ID",
  ],
  "prefixes a scrubber or a test matches": [
    "PHUX_CAPTURE_",
    "PHUX_DRAIN_",
    "PHUX_E2E_",
    "PHUX_GLASS_PREVIEW_",
    "PHUX_RESTORED_PROCESS_",
  ],
};

/** Paths whose `PHUX_*` words are history or generated, not live names. */
const SKIPPED = [
  /^\.beads\//,
  /^CHANGELOG\.md$/,
  /\.lock$/,
  /^tools\/src\/policy\/env-names\.test\.ts$/,
];

type Registry = { names: Set<string>; families: RegExp[]; prefixes: string[] };

/** The names and open families the reference page lists in backticks. */
function registry(page: string): Registry {
  const names = new Set<string>();
  const families: RegExp[] = [];
  const prefixes: string[] = [];
  for (const match of page.matchAll(/`(PHUX_[A-Z0-9_*]+)`/g)) {
    const word = match[1] ?? "";
    if (word === "PHUX_*") continue; // prose for the whole prefix, not a family
    if (!word.includes("*")) {
      names.add(word);
      continue;
    }
    families.push(new RegExp(`^${word.replace("*", "[A-Z0-9_]+")}$`));
    prefixes.push(word.slice(0, word.indexOf("*")));
  }
  return { names, families, prefixes };
}

function failures(files: Record<string, string>, known: Registry): string[] {
  const exempt = new Set(Object.values(NOT_VARIABLES).flat());
  const isKnown = (word: string) =>
    known.names.has(word) ||
    exempt.has(word) ||
    known.families.some((family) => family.test(word)) ||
    // Prose and scrubbers name a group by its prefix (`PHUX_PLUGIN_*`).
    (word.endsWith("_") &&
      [...known.names, ...known.prefixes].some((name) => name.startsWith(word)));
  const found: string[] = [];
  for (const [path, text] of Object.entries(files)) {
    if (SKIPPED.some((re) => re.test(path))) continue;
    text.split("\n").forEach((line, index) => {
      for (const [word] of line.matchAll(WORD)) {
        if (!isKnown(word)) found.push(`${path}:${index + 1}: ${word}`);
      }
    });
  }
  return found;
}

function trackedText(): Record<string, string> {
  const listed = Bun.spawnSync(["git", "-C", ROOT, "ls-files", "-z"]).stdout.toString();
  const files: Record<string, string> = {};
  for (const path of listed.split("\0").filter(Boolean)) {
    let bytes: Buffer;
    try {
      bytes = readFileSync(repoPath(path));
    } catch {
      continue; // a submodule or a path deleted in the working tree
    }
    if (!bytes.includes(0)) files[path] = bytes.toString("utf8");
  }
  return files;
}

test("every PHUX_* word in the repository is a name phux declares", () => {
  const known = registry(readFileSync(repoPath(REFERENCE), "utf8"));
  expect(known.names.size).toBeGreaterThan(100);
  // A new variable goes in crates/phux/src/environment/reserved.rs (then
  // `just docs-gen`). A plugin, distro or example names its own another way.
  expect(failures(trackedText(), known)).toEqual([]);
});

test("an undeclared name fails; a declared name, a family member and a prefix pass", () => {
  const known = registry(
    "`PHUX_SOCKET` `PHUX_PLUGIN_ID`, a `PHUX_*` name, `PHUX_*_SESSION_ID`, `PHUX_TEST_*`",
  );
  expect(
    failures(
      {
        "plugins/x/run.sh": "echo $PHUX_SOCKET $PHUX_X_DIR ${PHUX_CLAUDE_SESSION_ID}\n",
        "docs/a.md": "the `PHUX_PLUGIN_*` variables, `PHUX_TEST_HOOK`, MY_PHUX_DIR\nPHUX_SOCKE\n",
        "CHANGELOG.md": "PHUX_GONE\n",
      },
      known,
    ),
  ).toEqual(["plugins/x/run.sh:1: PHUX_X_DIR", "docs/a.md:2: PHUX_SOCKE"]);
});
