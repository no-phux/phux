// Run the whole unit pool to the end and say what is actually new.
//
// Unlike `just test`, this does not stop at the first failure, and it reads
// the result back: with --base every failure is rerun on that ref, so "this
// also fails on main" is a measurement rather than a claim. Exit 0 means
// nothing unexplained failed (with --base: nothing that passes on the base ref).
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { logged, sh, withEnv } from "./shell.ts";

const ENTITIES: Record<string, string> = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };

function unescapeXml(text: string): string {
  return text.replaceAll(/&(#x[0-9a-fA-F]+|#\d+|[a-z]+);/g, (whole, name: string) => {
    if (name.startsWith("#x")) return String.fromCodePoint(Number.parseInt(name.slice(2), 16));
    if (name.startsWith("#")) return String.fromCodePoint(Number(name.slice(1)));
    return ENTITIES[name] ?? whole;
  });
}

function attribute(tag: string, name: string): string {
  const match = new RegExp(`\\s${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`).exec(tag);
  return unescapeXml(match?.[1] ?? match?.[2] ?? "");
}

/**
 * Failed tests from a nextest JUnit report, one `binary-id test-name` per
 * line, sorted and unique: a testcase with a <failure> or <error> child.
 */
export function failedTests(junit: string): string[] {
  const failed = new Set<string>();
  const suites = /<testsuite\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testsuite>)/g;
  for (const suite of junit.matchAll(suites)) {
    const suiteName = attribute(suite[1] ?? "", "name");
    const cases = /<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g;
    for (const testcase of (suite[2] ?? "").matchAll(cases)) {
      if (/<(failure|error)\b/.test(testcase[2] ?? "")) {
        failed.add(`${suiteName} ${attribute(testcase[1] ?? "", "name")}`);
      }
    }
  }
  return [...failed].toSorted();
}

function lines(path: string): string[] {
  return existsSync(path)
    ? readFileSync(path, "utf8")
        .split("\n")
        .filter((line) => line !== "")
    : [];
}

function writeLines(path: string, values: readonly string[]): void {
  writeFileSync(path, values.map((line) => `${line}\n`).join(""));
}

function tail(path: string, count: number): string {
  const all = readFileSync(path, "utf8").split("\n");
  if (all.at(-1) === "") all.pop();
  return all.slice(-count).join("\n");
}

class Report {
  readonly work = join(ROOT, "target/nextest/report");
  readonly features: string[];

  constructor(readonly base: string) {
    // The pool's feature set: `just test-report` passes the recipe's
    // TEST_FEATURES so this shares `just test`'s build.
    this.features = (process.env["PHUX_TEST_FEATURES"] || "--features phux-server/measure")
      .split(/\s+/)
      .filter((word) => word !== "");
  }

  /** The explicit scrub is for --base: an older ref may predate the Cargo runner. */
  nextest(
    args: readonly string[],
    log: string,
    cwd: string,
    env: Record<string, string | undefined> = {},
  ): number {
    return logged(
      [
        "bash",
        join(ROOT, "dev/test-env-runner.sh"),
        "--all",
        "cargo",
        "nextest",
        "run",
        "--profile",
        "report",
        "--no-fail-fast",
        "--no-tests=warn",
        ...args,
      ],
      log,
      { cwd, env: withEnv({ ...env, PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE: "600" }) },
    );
  }

  /**
   * Rerun `failures` on the base ref, in a throwaway worktree that keeps its
   * own build directory so a second report does not start cold. Returns the
   * ones that also fail there. A test missing on the base did not fail there.
   */
  rerunOnBase(failures: readonly string[]): string[] {
    const tree = mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "phux-test-base."));
    rmSync(tree, { recursive: true });
    const added = sh(["git", "worktree", "add", "--quiet", "--detach", tree, this.base], {
      cwd: ROOT,
    });
    if (added.code !== 0)
      throw new Error(`git worktree add ${this.base} failed: ${added.stderr.trim()}`);
    try {
      const filter = failures
        .map((line) => {
          const [binary, ...test] = line.split(" ");
          return `(binary_id(=${binary}) & test(=${test.join(" ")}))`;
        })
        .join(" + ");
      status("info", `rerunning ${failures.length} failure(s) on ${this.base}`);
      mkdirSync(join(tree, ".config"), { recursive: true });
      copyFileSync(join(ROOT, ".config/nextest.toml"), join(tree, ".config/nextest.toml"));
      this.nextest(
        ["--workspace", ...this.features, "-E", filter],
        join(this.work, "base.log"),
        tree,
        {
          CARGO_TARGET_DIR: join(ROOT, "target/test-report-base"),
        },
      );
      const report = join(tree, "target/nextest/report/junit.xml");
      if (existsSync(report)) return failedTests(readFileSync(report, "utf8"));
      status("warn", `the rerun on ${this.base} produced no report; see ${this.work}/base.log`);
      return [];
    } finally {
      sh(["git", "worktree", "remove", "--force", tree], { cwd: ROOT });
    }
  }
}

function printSection(title: string, values: readonly string[]): void {
  if (values.length === 0) return;
  console.log(`\n${title}`);
  for (const line of values) console.log(`  ${line}`);
}

/** `[--base <ref>] [nextest args...]`; returns the exit code. */
export function testReport(base: string, args: readonly string[]): number {
  const report = new Report(base);
  const work = report.work;
  mkdirSync(work, { recursive: true });
  rmSync(join(work, "junit.xml"), { force: true });
  rmSync(join(work, "run.log"), { force: true });

  const selection = args.length === 0 ? ["--workspace", ...report.features] : args;
  const runLog = join(work, "run.log");
  const code = report.nextest(selection, runLog, ROOT);
  for (const line of lines(runLog)) if (/^ +Summary /.test(line)) console.log(line);
  const junit = join(work, "junit.xml");
  if (!existsSync(junit)) {
    process.stderr.write(`${tail(runLog, 30)}\n`);
    status("error", `test-report: nextest wrote no report (exit ${code}); see ${runLog}`);
    return 1;
  }

  const failed = failedTests(readFileSync(junit, "utf8"));
  writeLines(join(work, "failed.txt"), failed);
  let unexplained = failed;
  let alsoOnBase: string[] = [];
  if (base !== "" && unexplained.length > 0) {
    alsoOnBase = report.rerunOnBase(unexplained);
    const known = new Set(alsoOnBase);
    unexplained = unexplained.filter((line) => !known.has(line));
    writeLines(join(work, "introduced.txt"), unexplained);
  }
  writeLines(join(work, "also-on-base.txt"), alsoOnBase);
  writeLines(join(work, "unexplained.txt"), unexplained);

  printSection(`Failed, also failing on ${base || "base"}:`, alsoOnBase);
  printSection("Failed, UNEXPLAINED:", unexplained);
  console.log(`\nFull output: ${runLog}`);

  if (unexplained.length > 0) {
    status("error", `test-report: ${unexplained.length} unexplained failure(s).`);
    return 1;
  }
  if (code !== 0 && failed.length === 0) {
    process.stderr.write(`${tail(runLog, 30)}\n`);
    status(
      "error",
      `test-report: nextest failed (exit ${code}) with no failing test; see ${runLog}`,
    );
    return 1;
  }
  status("ok", "test-report: nothing unexplained failed.");
  return 0;
}
