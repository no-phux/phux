// Tiles that are no terminal: a text and a picture of a program that phux never heard of, which
// came through the door for creators, in the Blood client on a 2.0 server.
import { join, resolve } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";

const DESK = "desk";
const WORK = "work";

/** A creator with a picture and a text, which says who it is and how often somebody began to look. */
async function creator(): Promise<void> {
  const say = (message: object): void => console.log(JSON.stringify(message));
  const flavor = (name: string, format: string): object => ({
    name,
    title: name,
    opens: false,
    options_format: "live.none/1",
    outputs: [
      { name: "page", delivery: "snapshot", formats: [format], watch: { verbs: ["observe"] } },
    ],
    methods: [],
    facts: {
      placeable: true,
      needs_binding: false,
      can_be_bound_to: false,
      can_run_again: false,
      controllable: false,
      ends_with: "itself",
      holds_server: false,
      converses: false,
    },
  });
  const flavors = [flavor("text", "text/plain"), flavor("picture", "image/png")];
  const declaration = { name: "live.shows", version: "1.0.0", contract: 1, flavors };
  say({ type: "creator_register", declaration });
  const text = new Set<string>();
  let looks = 0;
  for await (const line of console) {
    const heard = JSON.parse(line) as Heard;
    const generation = heard.generation ?? 1;
    if (heard.type === "creator_ready") {
      for (const [external, name] of [
        ["text", "A text"],
        ["picture", "A picture"],
      ]) {
        const announce = { external, flavor: external, name };
        say({ type: "block_announce", generation, announce });
      }
      say({ type: "list_done", generation });
    }
    if (heard.type === "block_announced" && heard.external === "text") {
      const made = heard.answer?.ok;
      const block = (made?.new ?? made?.known)?.block.block;
      if (block !== undefined) text.add(block);
    }
    if (heard.type !== "block_watched" || !heard.watched) continue;
    const { block, run, output } = heard;
    const snapshot =
      block !== undefined && text.has(block)
        ? { format: "text/plain", body: btoa(`${process.argv[2]} looked at ${++looks}\n`) }
        : { format: "image/png", body: picture() };
    say({ type: "block_output", block, run, generation, output, item: { snapshot } });
  }
}

/** What the server says, as far as this creator reads it. */
interface Heard {
  readonly type: string;
  readonly generation?: number;
  readonly external?: string;
  readonly answer?: {
    /** One that it had when it was here before is known. */
    readonly ok?: { readonly new?: Announced; readonly known?: Announced };
  };
  readonly watched?: boolean;
  readonly block?: string;
  readonly run?: unknown;
  readonly output?: unknown;
}

interface Announced {
  readonly block: { readonly block: string };
}

/** A grey PNG. */
function picture(): string {
  const [width, height] = [64, 48];
  const part = (name: string, data: Buffer): Buffer => {
    const named = Buffer.concat([Buffer.from(name), data]);
    const [length, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(named));
    return Buffer.concat([length, named, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  // Eight bits of grey for each point, and a 0 before each row: it is not filtered.
  head[8] = 8;
  const row = Buffer.concat([Buffer.alloc(1), Buffer.alloc(width, 160)]);
  const rows = deflateSync(Buffer.concat(Array.from({ length: height }, () => row)));
  const parts = [part("IHDR", head), part("IDAT", rows), part("IEND", Buffer.alloc(0))];
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), ...parts]).toString("base64");
}

export async function showsCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const server = new Server(phux);
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  shows: ${what}`);
  };
  const block = (flavor: string): string => {
    const listed = JSON.parse(server.run("ls", "--json")) as {
      readonly blocks: readonly { readonly flavor: string; readonly at: string }[];
    };
    return listed.blocks.find((one) => one.flavor === flavor)?.at ?? "";
  };
  let shows: Bun.Subprocess | undefined;
  try {
    await desk.start();
    await server.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    const program = [process.execPath, join(import.meta.dir, "live-shows.ts")];
    const begin = (name: string): Bun.Subprocess => {
      const door = [resolve(phux), "--socket", server.socket, "creator", "run", "--"];
      return Bun.spawn([...door, ...program, name], {
        env: server.env,
        stdio: ["ignore", "ignore", "ignore"],
      });
    };
    shows = begin("first");
    await until("what it has", () => block("picture") !== "");
    const [here, words, grey] = [server.panes(WORK)[0] ?? "none", block("text"), block("picture")];
    keys(`clear; ${resolve(client)} attach ${server.socket} --name ${WORK}`, "Enter");
    await until("the first words", () => text().includes("Your session is live"));
    keys("Enter");

    server.run("insert-pane", here, words);
    await step("a text has a tile", () => /─ A text ─[^]*first looked at 1/.test(text()));
    server.run("insert-pane", words, grey);
    await step("and a picture", () => text().includes("─ A picture ─"));
    keys("C-a", "j");
    keys("x");
    await step("nothing is typed into a text, and it says so", () =>
      text().includes("nothing is typed there"),
    );
    keys("C-a", "z");
    await step("it can be all there is", () => !/─ A picture ─/.test(text()));
    keys("C-a", "z");
    await step("a picture that is back on the screen", () => text().includes("─ A picture ─"));
    keys("C-a", "k");
    keys("echo ty''ped", "Enter");
    await step("the terminal beside them works on", () => text().includes("typed"));

    shows.kill();
    await shows.exited;
    await step(
      "what it showed stays when it goes away",
      () => text().includes("is away") && text().includes("first looked at 1"),
    );
    shows = begin("second");
    await step("it goes on in its tile when it comes back", () =>
      text().includes("second looked at 1"),
    );
    keys("C-a", "j");
    keys("C-a", "x");
    await step("closing it asks", () => text().includes(`Kill pane ${words} (`));
    keys("y");
    await step("and it goes", () => !text().includes("looked at 1"));
  } finally {
    shows?.kill();
    await shows?.exited;
    await server.close();
    await desk.close();
  }
}

if (import.meta.main) await creator();
