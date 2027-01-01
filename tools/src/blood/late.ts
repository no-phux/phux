// A slow machine for the scripts of the desktop app: what comes from outside of the app comes late.
import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { connect, createServer, type Server as Listener, type Socket } from "node:net";
import { basename, dirname, join, resolve } from "node:path";
import { UsageError } from "../lib/command.ts";

/** The milliseconds of `DESK_LATE`; 0 without it. */
export function lateBy(said: string | undefined): number {
  if (said === undefined || said === "") return 0;
  if (!/^\d+$/.test(said))
    throw new UsageError(`DESK_LATE is milliseconds, such as 300, and not ${said}`);
  return Number(said);
}

/** What a server at a socket is called on its way through here. */
export interface Detour {
  /** Where the server is. */
  server: string;
  /** Where the app finds it. */
  socket: string;
}

/**
 * Puts a `phux` into `bin` that starts so much later. A script may put another in its place. The app calls it with
 * the socket that it knows itself, and phux needs the server's own: it starts a server there, and looks beside it
 * for one of 1.x.
 */
export function wrapPhux(
  phux: string,
  folder: string,
  bin: string,
  ms: number,
  more: { client?: string | undefined; way?: Detour | undefined } = {},
): void {
  const own = join(folder, "wrapped-phux");
  const { client, way } = more;
  // A test build has no terminal client of its own, and a pane may attach.
  const named = client === undefined ? "" : `PHUX_BLOOD_TUI='${resolve(client)}' `;
  const there =
    way === undefined
      ? ""
      : `if [ "$1 $2" = '--socket ${way.socket}' ]; then shift 2; set -- --socket '${way.server}' "$@"; fi\n`;
  const text = `#!/bin/sh\nsleep ${ms / 1000}\n${there}${named}exec "${phux}" "$@"\n`;
  writeFileSync(own, text, { mode: 0o755 });
  symlinkSync(own, join(bin, "phux"));
}

/** Whether a server takes calls there. */
async function answers(socket: string): Promise<boolean> {
  const { promise, resolve: say } = Promise.withResolvers<boolean>();
  const call = connect(socket);
  call.on("connect", () => {
    say(true);
  });
  call.on("error", () => {
    say(false);
  });
  const is = await promise;
  call.destroy();
  return is;
}

/** `folder` is for it alone: phux tells the line of a server by the name of its socket, so the name stays. */
export function detour(server: string, folder: string): Detour {
  return { server, socket: join(folder, basename(server)) };
}

/**
 * Opens the way to a server, on which it is heard so much later. A program in a pane is known by its process, so only
 * the app takes this way. It is closed while no server is there, as its own socket is. Answers what ends it.
 */
export async function lateServer(way: Detour, ms: number): Promise<() => void> {
  mkdirSync(dirname(way.socket));
  let over = false;
  let looks = false;
  let open: Listener | undefined;
  const pass = (app: Socket): void => {
    const upstream = connect(way.server);
    const end = (): void => {
      setTimeout(() => app.destroy(), ms);
      look().catch(() => app.destroy());
    };
    app.on("data", (data) => upstream.write(data));
    app.on("close", () => upstream.destroy()).on("error", () => upstream.destroy());
    upstream.on("data", (data) => setTimeout(() => app.write(data), ms));
    upstream.on("close", end).on("error", end);
  };
  const look = async (): Promise<void> => {
    if (looks) return;
    looks = true;
    while (!over && !(await answers(way.server))) {
      open?.close();
      open = undefined;
      await Bun.sleep(10);
    }
    if (!over && open === undefined) {
      const ready = Promise.withResolvers<undefined>();
      open = createServer(pass).listen(way.socket, () => {
        ready.resolve(undefined);
      });
      await ready.promise;
    }
    looks = false;
  };
  await look();
  return () => {
    over = true;
    open?.close();
  };
}
