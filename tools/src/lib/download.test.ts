import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { download, isNetwork } from "./download.ts";

/** Runs a git that says each of SAYS in turn and then succeeds: how often it ran, its pauses, and how it ended. */
function runs(...says: string[]): { ran: number; pauses: number[]; why: string } {
  const folder = mkdtempSync(join(tmpdir(), "download-"));
  const count = join(folder, "count");
  writeFileSync(count, "");
  const cases = says.map((said, at) => `${String(at + 1)}) echo '${said}' >&2; exit 128;;`);
  const git = `echo x >> '${count}'; case $(($(wc -l < '${count}'))) in ${cases.join(" ")} esac`;
  const pauses: number[] = [];
  let why = "";
  try {
    download(["sh", "-c", git], {}, (ms) => pauses.push(ms));
  } catch (error) {
    why = String(error);
  }
  const ran = readFileSync(count, "utf8").length / 2;
  rmSync(folder, { recursive: true });
  return { ran, pauses, why };
}

const LOST =
  "fatal: unable to access https://github.com/anomalyco/blood.git/: Failed to connect to github.com port 443 after 136149 ms: Could not connect to server";

test("what cannot be reached is asked for again, later each time, and then given up", () => {
  expect(runs(LOST, LOST)).toEqual({ ran: 3, pauses: [5000, 15_000], why: "" });
  const lost = runs(LOST, LOST, LOST, LOST, LOST);
  expect(lost).toMatchObject({ ran: 4, pauses: [5000, 15_000, 40_000] });
  expect(lost.why).toContain("Failed to connect");
});

test("what is refused is not asked for again", () => {
  for (const said of [
    "fatal: remote error: upload-pack: not our ref 0123456789",
    "fatal: could not read Username for https://github.com: terminal prompts disabled",
    "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403\nfatal: the remote end hung up unexpectedly",
    "fatal: unable to access x: The requested URL returned error: 404",
    "error: pathspec did not match",
  ]) {
    const { ran, why } = runs(said);
    expect(ran).toBe(1);
    expect(why).toContain(said.split("\n")[0] ?? "");
  }
});

test("a server that is busy counts as the network", () => {
  expect(isNetwork("The requested URL returned error: 503")).toBe(true);
  expect(isNetwork("The requested URL returned error: 429")).toBe(true);
  expect(isNetwork("fatal: early EOF")).toBe(true);
});

test("git says it in these words when nobody answers", () => {
  const folder = mkdtempSync(join(tmpdir(), "download-"));
  const pauses: number[] = [];
  const line = ["git", "ls-remote", "http://127.0.0.1:1/nothing.git"];
  const asks = () => download(line, { cwd: folder }, (ms) => pauses.push(ms));
  expect(asks).toThrow("127.0.0.1");
  expect(pauses).toHaveLength(3);
  rmSync(folder, { recursive: true });
});
