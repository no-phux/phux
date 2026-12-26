#!/usr/bin/env bun
// Runs a client inside a real terminal, and asks that terminal how it stands before and after.
//
//     outer-inside.ts DIR COMMAND...
//
// DIR/before and DIR/after get the answers, DIR/pid the client's process, DIR/typed what a shell
// would find typed after it.
import { renameSync, writeFileSync } from "node:fs";

const MODES = [1, 9, 12, 25, 47, 66, 1000, 1002, 1003, 1004, 1005, 1006, 1015, 1016, 1047, 1049];
const LATER = [69, 2004, 2026, 2031];
const ASKED = [...MODES, ...LATER].map((mode) => `\x1b[?${mode}$p`).join("");
/** The kitty flags, the cursor's shape and colour, and last what every terminal answers. */
const ALL = `${ASKED}\x1b[?u\x1bP$q q\x1b\\\x1b]12;?\x1b\\\x1b[c`;

const [folder = "", ...command] = process.argv.slice(2);
const { stdin, stdout } = process;
let heard = "";
const take = (data: Buffer): void => {
  heard += data.toString("latin1");
};

async function ask(): Promise<string> {
  heard = "";
  stdout.write(ALL);
  // oxlint-disable-next-line no-control-regex -- the answer to the last question
  for (let i = 0; i < 150 && !/\x1b\[\?[\d;]*c/.test(heard); i++) await Bun.sleep(20);
  await Bun.sleep(50);
  return heard.replaceAll("\x1b", "^[").replaceAll("^[[?", "\n^[[?");
}

function write(name: string, text: string): void {
  writeFileSync(`${folder}/${name}.new`, text);
  renameSync(`${folder}/${name}.new`, `${folder}/${name}`);
}

const settings = (): string =>
  Bun.spawnSync(["stty", "-g"], { stdin: "inherit" }).stdout.toString();

const cooked = settings();
stdin.setRawMode(true);
stdin.on("data", take);
const before = await ask();
stdin.setRawMode(false);
stdin.pause();
write("before", `${before}\n${cooked}`);

const child = Bun.spawn(command, {
  stdin: "inherit",
  stdout: "inherit",
  stderr: Bun.file(`${folder}/said`),
});
write("pid", String(child.pid));
await child.exited;

const left = settings();
stdin.setRawMode(true);
heard = "";
stdin.resume();
await Bun.sleep(300);
write("typed", heard);
const after = await ask();
write("after", `${after}\n${left}`);
await Bun.sleep(60_000);
