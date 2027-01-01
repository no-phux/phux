// Whether an archive of compiled tests (`just test-archive`) has every program that its jobs are to run. nextest
// runs what it finds, and says nothing of one that is not there.
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { table } from "../lib/value.ts";
import { E2E_BINARIES, selectE2e } from "../dev/e2e.ts";

const LIST = "target/nextest/binaries-metadata.json";

/** The programs in FILE. nextest puts its list first, so the rest is not read. */
function programsIn(file: string): string[] {
  // A Mac may have GNU's tar first on its PATH, so the system's own is named.
  const tar = process.platform === "darwin" ? "/usr/bin/tar -q" : "tar --occurrence=1";
  const read = `zstd -dc --long=27 "$1" 2> /dev/null | ${tar} -xO -f - "$2"`;
  const said: unknown = JSON.parse(capture(["sh", "-c", read, "sh", file, LIST]));
  return Object.keys(table(table(said)["rust-binaries"]));
}

/** Those that PROGRAMS lack of TARGETS (`package:program:features`, with commas), and of phux's end-to-end tests. */
export function missing(programs: readonly string[], targets: string, e2e: boolean): string[] {
  const chosen = targets.split(",").filter(Boolean);
  const ids = chosen.map((each) => each.split(":", 2).join("::"));
  // Of a few chosen ones no others run.
  const names = new Set(e2e ? selectE2e(targets).targets : []);
  const own = E2E_BINARIES.filter((id) => names.has(id.slice(id.indexOf("::") + 2)));
  return [...new Set([...ids, ...own])].filter((id) => !programs.includes(id));
}

export function check(file: string, targets: string, e2e: boolean): number {
  const lacks = missing(programsIn(file), targets, e2e);
  if (lacks.length > 0) throw new Failure(`the archive lacks ${lacks.join(", ")}`);
  return 0;
}
