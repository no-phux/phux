// The phux that people have is installed by one script, which knows blood's last build by its commit.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { job, run, steps, workflow } from "./workflows.ts";

test("the last blood is tried by the one that people have, and not by next", () => {
  for (const [file, id, name] of [
    ["build-cli.yml", "build", "Upgrade the servers that people have"],
    ["build-cli.yml", "mac-upgrade", "Upgrade the servers that people have"],
    ["desk-proof.yml", "linux", "Use it with the phux that people have"],
  ] as const) {
    const step = steps(job(workflow(file), id)).find((one) => one["name"] === name);
    expect(run(step ?? {})).toContain('bash packaging/published-phux.sh "$CHANNEL" ');
  }
  // The installer takes next for blood, unless a commit is named.
  const script = readFileSync(repoPath("packaging/published-phux.sh"), "utf8");
  expect(script).toContain("channels/blood.json");
  expect(script).toContain('--channel "$channel" ${was:+--revision "$was"}');
});
