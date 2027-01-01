#!/usr/bin/env bun
// The terminal between a client and the pane it is watched in.
//
//     relay.ts DIR COMMAND...
//
// Runs COMMAND on a pseudo-terminal of its own and joins it to this terminal.
// DIR/in is a FIFO whose bytes are typed at COMMAND as they are, which is how a
// probe sends mouse reports and pastes. DIR/out gets every byte COMMAND writes
// and DIR/pid its process id. DIR/size is the size to give it, as `100x30`, and
// DIR/sized the one it has; it is not started before the first is there. DIR/end gets its exit status (a signal is
// negative), then `cooked` or `raw` for how it left its terminal.
import {
  constants as files,
  createReadStream,
  existsSync,
  openSync,
  readFileSync,
  renameSync,
  writeFileSync,
  writeSync,
} from "node:fs";
import { constants } from "node:os";

/** ECHO and ICANON, which Linux and macOS number differently. */
const COOKED = process.platform === "darwin" ? 0x8 | 0x100 : 0x8 | 0x2;

const [folder, ...command] = process.argv.slice(2);
if (folder === undefined || command.length === 0) {
  console.error("usage: relay.ts DIR COMMAND...");
  process.exit(2);
}

const { stdin, stdout } = process;
stdin.setRawMode(true);

function size(): { text: string; cols: number; rows: number } {
  const text = readFileSync(`${folder}/size`, "utf8");
  const [cols = 0, rows = 0] = text.split("x").map(Number);
  return { text, cols, rows };
}

while (!existsSync(`${folder}/size`)) await Bun.sleep(20);
let current = size();
const log = openSync(`${folder}/out`, "w");
// Made by the spawn: only then is it the terminal that controls COMMAND, and that
// window changes and a hangup reach it through.
const child = Bun.spawn(command, {
  terminal: {
    cols: current.cols,
    rows: current.rows,
    data(_, data) {
      writeSync(log, data);
      stdout.write(data);
    },
  },
});
const { terminal } = child;
if (terminal === undefined) throw new Error("no terminal");
writeFileSync(`${folder}/sized`, current.text);
writeFileSync(`${folder}/pid`, String(child.pid));

stdin.on("data", (data: Buffer) => terminal.write(new Uint8Array(data)));
// Opened to write as well, so that the FIFO never ends when a probe closes it.
const typed = openSync(`${folder}/in`, files.O_RDWR);
createReadStream("", { fd: typed }).on("data", (data) => {
  terminal.write(typeof data === "string" ? data : new Uint8Array(data));
});
setInterval(() => {
  const now = size();
  if (now.text === current.text) return;
  current = now;
  terminal.resize(now.cols, now.rows);
  writeFileSync(`${folder}/sized`, now.text);
}, 50);

await child.exited;
// What it wrote last may still be on its way here.
await Bun.sleep(200);
const { exitCode, signalCode } = child;
const signals: Record<string, number> = constants.signals;
const status = exitCode ?? -(signals[signalCode ?? ""] ?? 0);
const cooked = (terminal.localFlags & COOKED) === COOKED;
writeFileSync(`${folder}/end.new`, `${status} ${cooked ? "cooked" : "raw"}\n`);
renameSync(`${folder}/end.new`, `${folder}/end`);
// The timer keeps the pane, so what the client left on the screen can still be read.
