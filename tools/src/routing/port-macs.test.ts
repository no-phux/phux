// The Macs of port.yml, which builds and tests phux in Blood.
import { expect, test } from "bun:test";
import { str, table } from "../lib/value.ts";
import { jobs, needs, workflow } from "../policy/workflows.ts";

test("the phux that nobody gets yet takes one Mac of main at most, and none for a release", () => {
  const lanes = jobs(workflow("port.yml"));
  for (const id of ["mac", "edge-mac"]) {
    const lane = table(lanes[id]);
    expect(str(table(lane["concurrency"])["group"])).toMatch(
      /^\$\{\{ github\.ref == 'refs\/heads\/main' (&& matrix\.os == 'macos-26' )?&& 'port-mac' \|\|/,
    );
    // Its plan leaves out what has other versions and nothing else.
    expect(needs(lane)).toContain("plan");
    expect(str(lane["if"])).toMatch(/needs\.plan\.result == 'skipped' \|\| needs\.plan\.outputs\./);
  }
});
