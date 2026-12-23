// The part of the live check about a pane whose state comes damaged, or from a server that has only
// replays to send: every row is there in the end, and the person is told when it took another try.
import { connect, createServer, type Server as Listener, type Socket } from "node:net";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";

const DESK = "desk";
const WORK = "work";
const LINES = 3000;
const BOOTSTRAP_BEGIN = 0x93;
const BOOTSTRAP_CHUNK = 0x94;
const HISTORY_PAGE = 0x96;
/** Field 4 of a BOOTSTRAP_BEGIN whose pane comes as the server's own state of it. */
const NATIVE = Buffer.from([4, 2, 1, 5]);
/** The client's HELLO up to the forms of a pane it takes: 10 is both, 2 the replay alone. */
const OFFER = Buffer.from([0, 5, 7, 3, 1, 0, 0, 10]);
const PLAIN = "in a form this client cannot read";

type Harm = "nothing" | "screen" | "history" | "offer";

/** For each time the client attached, whether its pane came natively. */
interface Seen {
  readonly attached: boolean[];
  harmed: number;
}

function harms(harm: Harm, frame: Buffer, native: boolean): boolean {
  const type = frame[4];
  if (harm === "screen") return native && type === BOOTSTRAP_CHUNK;
  return harm === "history" && type === HISTORY_PAGE;
}

/** Takes the client's offer of native state out of its HELLO. */
function unoffered(data: Buffer): Buffer {
  const at = data.indexOf(OFFER);
  if (at < 0) return data;
  const plain = Buffer.from(data);
  plain[at + 7] = 2;
  return plain.fill(0, at + 8, at + 20);
}

/** Stands between the client and its server, and damages what `harm` says. */
async function between(
  socket: string,
  server: string,
  harm: Harm,
  seen: Seen,
): Promise<Listener> {
  const listener = createServer((client: Socket) => {
    const upstream = connect(server);
    let rest = Buffer.alloc(0);
    let native = false;
    let first = true;
    client.on("data", (data: Buffer) => {
      upstream.write(harm === "offer" ? unoffered(data) : data);
    });
    upstream.on("data", (data: Buffer) => {
      rest = Buffer.concat([rest, data]);
      while (rest.length >= 5 && rest.length >= 4 + rest.readUInt32BE(0)) {
        const end = 4 + rest.readUInt32BE(0);
        const frame = Buffer.from(rest.subarray(0, end));
        rest = rest.subarray(end);
        if (frame[4] === BOOTSTRAP_BEGIN) {
          native = frame.includes(NATIVE);
          // A pane is sent again after a resize.
          if (first) seen.attached.push(native);
          first = false;
        }
        if (harms(harm, frame, native)) {
          const at = frame.length - 20;
          frame[at] = (frame[at] ?? 0) ^ 0x41;
          seen.harmed += 1;
        }
        client.write(frame);
      }
    });
    const end = (): void => {
      client.destroy();
      upstream.destroy();
    };
    for (const side of [client, upstream]) side.on("close", end).on("error", end);
  });
  const ready = Promise.withResolvers<undefined>();
  listener.listen(socket, () => {
    ready.resolve(undefined);
  });
  await ready.promise;
  return listener;
}

const CASES: readonly { harm: Harm; what: string; attached: readonly boolean[] }[] = [
  { harm: "nothing", what: "a pane from the server's own state", attached: [true] },
  { harm: "screen", what: "a damaged screen comes again as a replay", attached: [true, false] },
  { harm: "history", what: "damaged history comes again as a replay", attached: [true, false] },
  { harm: "offer", what: "a server that has only replays", attached: [false] },
];

export async function harmCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const work = new Server(phux);
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
  };
  const attach = async (what: string, again: boolean, socket: string): Promise<void> => {
    keys(`clear; ${resolve(client)} attach ${socket} --name ${WORK}`, "Enter");
    await step(`${what}: the newest line`, () => text().includes(`row ${LINES} of it`));
    if (again) await step(`${what}: the reason`, () => text().includes(PLAIN));
    else if (text().includes(PLAIN)) throw new Failure(`${what}: said ${PLAIN}`);
    // Puts away the card of a first attach. The program echoes it.
    keys("Enter");
    await Bun.sleep(500);
    keys("C-a", "[");
    keys("g");
    await step(`${what}: the oldest line`, () => text().includes("row 1 of it"));
    keys("q");
    keys("C-a", "d");
    await step(`${what}: detached`, () => text().includes("detached from"));
  };
  try {
    await desk.start();
    await work.start();
    const program = `seq -f 'row %.0f of it' 1 ${LINES}; exec cat`;
    work.run("new", "--json", "-s", WORK, "--", "/bin/sh", "-c", program);
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    await until("the lines to be written", () =>
      work.screen(WORK).lines.some((line) => line.includes(`row ${LINES} of it`)),
    );
    for (const { harm, what, attached } of CASES) {
      const seen: Seen = { attached: [], harmed: 0 };
      const socket = join(work.dir, harm);
      const listener = await between(socket, work.socket, harm, seen);
      const again = attached.length > 1;
      try {
        await attach(what, again, socket);
      } finally {
        listener.close();
      }
      if (seen.attached.join() !== attached.join() || again !== seen.harmed > 0) {
        throw new Failure(`${what}: native ${seen.attached.join()}, damaged ${seen.harmed}`);
      }
      say(`ok  ${what}`);
    }
  } finally {
    await desk.close();
    await work.close();
  }
}
