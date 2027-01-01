// Refuse a pull request that silently undoes a change already on main.
//
// A squash merge applies the PR's diff against its merge base. When the PR's
// branch carries stale copies of files (an old checkout, a conflict taken
// "ours"), that diff swaps another PR's new lines back to the old ones and
// nobody sees it in review: #3334 undid #3301, #3338 undid #3332.
//
// For every line the PR removes, blame names the main commit C that wrote it.
// When the lines the PR adds in its place are the very lines C removed, the PR
// puts C's change back. A PR that edits C's lines further adds new text, so it
// does not match. A deliberate revert says so (docs/ci.md#stale-reverts).
import { Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";

/**
 * The PR undoes C when it re-adds at least this many of C's removed lines and
 * they are at least two thirds of what it adds where it removes C's lines.
 * ponytail: thresholds from 150 merged PRs (reverts 86-100%, edits at most
 * 40%); retune if a real edit trips it.
 */
const MIN_RESTORED = 3;

export interface Finding {
  commit: string;
  subject: string;
  /** Lines C removed that the PR adds back. */
  restored: number;
  /** Meaningful lines the PR adds in the hunks where it removes C's lines. */
  added: number;
  /** Files where the PR removes lines C wrote. */
  files: string[];
}

interface Hunk {
  oldStart: number;
  oldCount: number;
  added: string[];
}

/** `git diff -U0` per file at the old side: the removed ranges and their added lines. */
function hunks(cwd: string, base: string, head: string): Map<string, Hunk[]> {
  const out = git(
    [
      "-c",
      "core.quotePath=false",
      "diff",
      "-U0",
      "--no-renames",
      "--no-color",
      "--no-ext-diff",
      base,
      head,
    ],
    cwd,
  );
  const files = new Map<string, Hunk[]>();
  let current: Hunk[] | undefined;
  let hunk: Hunk | undefined;
  for (const line of out.split("\n")) {
    if (line.startsWith("diff --git ")) {
      current = undefined;
      hunk = undefined;
    } else if (line.startsWith("--- ")) {
      current = undefined;
      if (line.startsWith("--- a/")) files.set(line.slice(6), (current = []));
    } else if (line.startsWith("+++ ")) {
      // header, not content
    } else if (line.startsWith("@@ ")) {
      const match = /^@@ -(\d+)(?:,(\d+))? /.exec(line);
      hunk = undefined;
      if (match !== null && current !== undefined) {
        hunk = { oldStart: Number(match[1]), oldCount: Number(match[2] ?? "1"), added: [] };
        current.push(hunk);
      }
    } else if (line.startsWith("+") && hunk !== undefined) {
      hunk.added.push(line.slice(1));
    }
  }
  for (const [path, list] of files) {
    // Without a line in its place a removed one puts nothing back, and blaming whole deleted files takes an hour.
    const removing = list.filter((h) => h.oldCount > 0 && h.added.some((l) => meaningful(l)));
    if (removing.length === 0) files.delete(path);
    else files.set(path, removing);
  }
  return files;
}

interface Blamed {
  commit: string;
  subject: string;
  /** `<C^>:<path>` and `<C>:<path>`, for the diff of what C did to this file. */
  before: string | undefined;
  after: string;
  boundary: boolean;
}

/** Who wrote each removed line at `base`, keyed by the hunk it falls in. */
function blame(cwd: string, base: string, path: string, list: Hunk[]): Blamed[][] {
  const ranges = list.flatMap((h) => ["-L", `${h.oldStart},${h.oldStart + h.oldCount - 1}`]);
  const out = git(["blame", "--line-porcelain", ...ranges, base, "--", path], cwd);
  const byHunk: Blamed[][] = list.map(() => []);
  const fresh = (commit = "", line = 0) => ({
    commit,
    line,
    subject: "",
    before: undefined as string | undefined,
    after: "",
    boundary: false,
  });
  let entry = fresh();
  for (const line of out.split("\n")) {
    const header = /^([0-9a-f]{40}) \d+ (\d+)/.exec(line);
    if (header !== null) {
      entry = fresh(header[1], Number(header[2]));
    } else if (line.startsWith("summary ")) entry.subject = line.slice(8);
    else if (line === "boundary") entry.boundary = true;
    else if (line.startsWith("previous ")) {
      const [sha, ...name] = line.slice(9).split(" ");
      entry.before = `${sha}:${name.join(" ")}`;
    } else if (line.startsWith("filename ")) entry.after = `${entry.commit}:${line.slice(9)}`;
    else if (line.startsWith("\t")) {
      const at = entry.line;
      const index = list.findIndex((h) => at >= h.oldStart && at < h.oldStart + h.oldCount);
      if (index >= 0) byHunk[index]?.push(entry);
    }
  }
  return byHunk;
}

/** A line worth matching: not blank, not a lone brace or bracket. */
function meaningful(line: string): boolean {
  return /[A-Za-z0-9].*[A-Za-z0-9]/.test(line);
}

/** The trimmed meaningful lines commit C removed from one file. */
function removedBy(cwd: string, blamed: Blamed, cache: Map<string, Set<string>>): Set<string> {
  if (blamed.before === undefined) return new Set();
  const key = `${blamed.before} ${blamed.after}`;
  let removed = cache.get(key);
  if (removed === undefined) {
    const out = git(
      ["diff", "-U0", "--no-color", "--no-ext-diff", blamed.before, blamed.after],
      cwd,
    );
    removed = new Set(
      out
        .split("\n")
        .filter((l) => l.startsWith("-") && !l.startsWith("--- "))
        .map((l) => l.slice(1).trim())
        .filter(meaningful),
    );
    cache.set(key, removed);
  }
  return removed;
}

/** The commits on `base` whose changes `head` puts back, most restored lines first. */
export function staleReverts(cwd: string, base: string, head: string): Finding[] {
  const found = new Map<string, Finding>();
  const cache = new Map<string, Set<string>>();
  for (const [path, list] of hunks(cwd, base, head)) {
    const byHunk = blame(cwd, base, path, list);
    byHunk.forEach((lines, index) => {
      const added = (list[index]?.added ?? []).map((l) => l.trim()).filter(meaningful);
      const seen = new Set<string>();
      for (const blamed of lines) {
        if (blamed.boundary || seen.has(blamed.commit)) continue;
        seen.add(blamed.commit);
        const removed = removedBy(cwd, blamed, cache);
        const finding = found.get(blamed.commit) ?? {
          commit: blamed.commit,
          subject: blamed.subject,
          restored: 0,
          added: 0,
          files: [],
        };
        finding.restored += added.filter((l) => removed.has(l)).length;
        finding.added += added.length;
        if (!finding.files.includes(path)) finding.files.push(path);
        found.set(blamed.commit, finding);
      }
    });
  }
  return [...found.values()]
    .filter((f) => f.restored >= MIN_RESTORED && f.restored * 3 >= f.added * 2)
    .toSorted((a, b) => b.restored - a.restored);
}

/**
 * Commits the PR says it means to undo: the whole PR when its title (the
 * squash subject; with no title, the newest commit subject) is a revert, else each `Reverts: <sha|#PR>` or git's
 * `This reverts commit <sha>` line in its title, body or commit messages.
 */
export function waived(text: string, finding: Finding): boolean {
  if (/^\s*revert\b/i.test(text)) return true;
  const named = [...text.matchAll(/^\s*(?:Reverts:?|This reverts commit)\s+(\S+?)\.?$/gim)].map(
    (m) => (m[1] ?? "").replace(/^[\w.-]+\/[\w.-]+(?=#)/, "").toLowerCase(),
  );
  const pr = /\(#(\d+)\)$/.exec(finding.subject)?.[1];
  return named.some(
    (token) =>
      (/^[0-9a-f]{7,40}$/.test(token) && finding.commit.startsWith(token)) ||
      (pr !== undefined && token === `#${pr}`),
  );
}

/** The CLI: compare HEAD (or `head`) with its merge base on `ref`; exit 1 on an unwaived finding. */
export function staleRevertCheck(cwd: string, ref: string, head: string, prText: string): number {
  let base: string;
  try {
    base = git(["merge-base", ref, head], cwd).trim();
  } catch {
    throw new Failure(
      `stale-revert: no merge base between ${ref} and ${head}; fetch it (git fetch origin main)`,
    );
  }
  const messages = git(["log", "--format=%B", `${base}..${head}`], cwd);
  const text = `${prText}\n${messages}`;
  const findings = staleReverts(cwd, base, head);
  const blocking = findings.filter((f) => !waived(text, f));
  for (const f of findings.filter((f) => waived(text, f))) {
    console.log(`stale-revert: ${f.commit.slice(0, 9)} ${f.subject}: undone on purpose`);
  }
  if (blocking.length === 0) {
    console.log("stale-revert: ok, no change already on main is undone by accident");
    return 0;
  }
  for (const f of blocking) {
    const message =
      `this PR puts back ${f.restored} lines that ${f.commit.slice(0, 9)} "${f.subject}" ` +
      `had changed (${f.restored} of the ${f.added} lines it adds there), in ${f.files.join(", ")}`;
    console.log(
      process.env.GITHUB_ACTIONS === "true" ? `::error::${message}` : `stale-revert: ${message}`,
    );
  }
  console.log(
    [
      "",
      "The branch likely carries stale copies of those files. Rebase onto origin/main and",
      "take main's side of each listed file, then reapply only your own edits. If undoing",
      "that change is the point, add a `Reverts: <sha or #PR>` line to the PR body or a",
      "commit message, or title the PR `revert: ...` (docs/ci.md#stale-reverts).",
    ].join("\n"),
  );
  return 1;
}
