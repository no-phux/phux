// A slow machine for the scripts of the desktop app: what comes from outside of the app comes late.
import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { connect, createServer, type Server as Listener } from "node:net";
import { basename, join, resolve } from "node:path";
import { UsageError } from "../lib/command.ts";

/** The milliseconds of `DESK_LATE`; 0 without it. */
export function lateBy(said: string | undefined): number {
  if (said === undefined || said === "") return 0;
  if (!/^\d+$/.test(said))
    throw new UsageError(`DESK_LATE is milliseconds, such as 300, and not ${said}`);
  return Number(said);
}

/** Puts a `phux` into `bin` that starts so much later. A script may put another in its place. */
export function wrapPhux(
  phux: string,
  folder: string,
  bin: string,
  ms: number,
  client?: string,
): void {
  const own = join(folder, "wrapped-phux");
  // A test build has no terminal client of its own, and a pane may attach.
  const named = client === undefined ? "" : `PHUX_BLOOD_TUI='${resolve(client)}' `;
  const text = `#!/bin/sh\nsleep ${ms / 1000}\n${named}exec "${phux}" "$@"\n`;
  writeFileSync(own, text, { mode: 0o755 });
  symlinkSync(own, join(bin, "phux"));
}

/** The way to the server at `socket` on which it is heard so much later. A program in a pane is known by its process, so only the app takes this way. */
export interface LateWay {
  socket: string;
  listener: Listener;
}

/** `folder` is for it alone: phux tells the line of a server by the name of its socket, so the name stays. */
export async function lateServer(server: string, folder: string, ms: number): Promise<LateWay> {
  mkdirSync(folder);
  const socket = join(folder, basename(server));
  const listener = createServer((app) => {
    const upstream = connect(server);
    const end = (): void => {
      setTimeout(() => app.destroy(), ms);
    };
    app.on("data", (data) => upstream.write(data));
    app.on("close", () => upstream.destroy()).on("error", () => upstream.destroy());
    upstream.on("data", (data) => setTimeout(() => app.write(data), ms));
    upstream.on("close", end).on("error", end);
  });
  const ready = Promise.withResolvers<undefined>();
  listener.listen(socket, () => {
    ready.resolve(undefined);
  });
  await ready.promise;
  return { socket, listener };
}
