// Stands in for `phux-voice` in the scripts of the desktop app: it says what the program says (`blood/voice/said.blood`)
// and hears nothing. SPEAKS is what it writes, and with SPEAKS=no-model it has no model until it fetched one.
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { str, table } from "../lib/value.ts";

const TEXT = process.env["SPEAKS"] ?? "Run the tests again and tell me which one fails";
const MODEL = join(process.env["HOME"] ?? "/", "model");
const say = (line: Record<string, unknown>) => process.stdout.write(`${JSON.stringify(line)}\n`);

if (process.argv.includes("fetch")) {
  for (const at of [0, 20, 45, 45, 80, 100]) {
    say({ say: "got", at });
    await Bun.sleep(150);
  }
  writeFileSync(MODEL, "");
  process.exit(0);
}

const lacks = TEXT === "no-model" && !existsSync(MODEL);
say(
  lacks
    ? { say: "no-model", why: "The voice model is not on this computer." }
    : { say: "ready", ms: 1 },
);
let speaks: Timer | undefined;
let said = "";
for await (const line of console) {
  const told = table(JSON.parse(line));
  const id = Number(told["id"]);
  const does = str(told["do"]);
  if (lacks) say({ say: "failed", id, why: "The voice model is not on this computer." });
  else if (does === "start") {
    say({ say: "hears", id });
    const words = TEXT === "no-model" ? ["Now", "it", "hears"] : TEXT.split(" ");
    let step = 0;
    said = "";
    speaks = setInterval(() => {
      step += 1;
      say({
        say: "loud",
        id,
        at: Math.round(45 + 40 * Math.sin(step / 1.7) + 15 * Math.sin(step * 2.3)),
      });
      const more = words[step / 3 - 1];
      if (step % 3 !== 0 || more === undefined) return;
      said = `${said} ${more}`.trim();
      say({ say: "words", id, text: said });
    }, 40);
  } else if (does === "stop") {
    clearInterval(speaks);
    setTimeout(() => say({ say: "done", id, text: said === "" ? "" : `${said}.`, cut: "" }), 300);
  }
}
