#!/usr/bin/env bun
// A video as a tile of a phux 2.0 server: `phux creator run -- bun film.ts FILE`.
// ffmpeg draws it, phux shows it, and neither knows of the other. docs/creators.md has every message.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename, resolve } from "node:path";
import { createInterface } from "node:readline";

type Json = Record<string, any>;
const file = resolve(Bun.argv[2] ?? "");
if (Bun.argv[2] === undefined || !existsSync(file)) {
  console.error("usage: phux creator run -- bun film.ts FILE");
  process.exit(2);
}
/** The same film is the same tile, and nobody reads a path in its id. */
const external = `film-${Bun.hash(file).toString(36)}`;
const memory = `${process.env["HOME"]}/.phux-${external}.json`;
const encode = (value: string | Uint8Array): string => Buffer.from(value).toString("base64");

const method = (name: string, reads: boolean, args: Json = {}): Json => ({
  name,
  effect: reads ? "read" : "write",
  need: { verbs: [reads ? "observe" : "input"] },
  drives: !reads,
  args_schema: JSON.stringify({ type: "object", properties: args }),
  repeat: reads ? "safe" : "once",
  timeout_ms: 10_000,
});
const declaration = {
  name: `my.${external}`,
  version: "1.0.0",
  contract: 1,
  flavors: [
    {
      name: "film",
      title: "Film",
      opens: false,
      options_format: "film.none/1",
      outputs: [
        {
          name: "picture",
          delivery: "snapshot",
          formats: ["image/jpeg"],
          watch: { verbs: ["observe"] },
        },
      ],
      input: ["terminal.event/1"],
      size: "pixels",
      methods: [
        method("play", false),
        method("pause", false),
        method("seek", false, { seconds: { type: "number" } }),
        method("look", true),
      ],
      facts: {
        placeable: true,
        needs_binding: false,
        can_be_bound_to: false,
        can_run_again: false,
        controllable: true,
        ends_with: "itself",
        holds_server: false,
        converses: false,
      },
    },
  ],
};

type Memory = { proof?: string; from: number; since?: number | undefined };
/** Where the film was at `since`, and since when it plays. Its clock runs whether or not somebody looks. */
const kept: Memory = existsSync(memory)
  ? JSON.parse(readFileSync(memory, "utf8"))
  : { from: 0, since: Date.now() };
const keep = (): void => writeFileSync(memory, JSON.stringify(kept), { mode: 0o600 });
const now = (): number =>
  kept.from + (kept.since === undefined ? 0 : (Date.now() - kept.since) / 1000);

let size = { width: 1280, height: 720 };
let watched = false;
let run: Json = {};
let credit = 0;
const waiting: string[] = [];
let newest: Uint8Array | undefined;
let drawing: Bun.Subprocess | undefined;

const write = (line: string): void => void process.stdout.write(`${line}\n`);

/** Everything goes in order, and a picture only when nothing else waits: the newest, never a list. */
function flush(): void {
  for (;;) {
    const picture = waiting.length === 0 ? newest : undefined;
    const item = picture && { snapshot: { format: "image/jpeg", body: encode(picture) } };
    const line = item
      ? JSON.stringify({ type: "block_output", ...run, output: "picture", item })
      : waiting[0];
    if (line === undefined || line.length > credit) return;
    credit -= line.length;
    if (item) newest = undefined;
    else waiting.shift();
    write(line);
  }
}
/** What is said here is ASCII, so its length is its bytes. */
function say(message: Json): void {
  waiting.push(JSON.stringify(message).replace(/[^ -~]/g, "?"));
  flush();
}

function ffmpeg(before: string[], after: string[]): Bun.Subprocess<"ignore", "pipe", "inherit"> {
  const fits = `scale=${size.width}:${size.height}:force_original_aspect_ratio=decrease`;
  const args = ["-loglevel", "error", ...before, "-ss", String(now()), "-i", file, "-vf", fits];
  const jpeg = ["-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-q:v", "5", "-f", "image2pipe", "-"];
  return Bun.spawn(["ffmpeg", ...args, ...after, ...jpeg], {
    stdio: ["ignore", "pipe", "inherit"],
  });
}

/** Draws from where the film is now: all of it while it plays, and one picture while it stands. */
async function draw(): Promise<void> {
  drawing?.kill("SIGKILL");
  drawing = undefined;
  if (!watched) return;
  const plays = isPlaying();
  const begins = now();
  let isFirst = true;
  const mine = ffmpeg(plays ? ["-re"] : [], plays ? [] : ["-frames:v", "1"]);
  drawing = mine;
  let bytes = Buffer.alloc(0);
  for await (const some of mine.stdout) {
    if (drawing !== mine) return;
    // ffmpeg took a moment to begin, and the film did not go on meanwhile.
    if (plays && isFirst) Object.assign(kept, { from: begins, since: Date.now() });
    if (plays && isFirst) keep();
    isFirst = false;
    bytes = Buffer.concat([bytes, some]);
    // Within a JPEG no 0xff is followed by 0xd9 but at its end.
    for (
      let end = bytes.indexOf("ffd9", 0, "hex");
      end >= 0;
      end = bytes.indexOf("ffd9", 0, "hex")
    ) {
      newest = bytes.subarray(0, end + 2);
      bytes = bytes.subarray(end + 2);
      flush();
    }
  }
  // It came to its end, where it stands until somebody plays it from the start.
  if (plays && drawing === mine && (await mine.exited) === 0) go(0, false);
}

function go(to: number, plays: boolean): void {
  kept.from = Math.max(0, to);
  kept.since = plays ? Date.now() : undefined;
  keep();
  say({ type: "block_status", ...run, activity: plays ? "working" : "idle" });
  void draw();
}

const isPlaying = (): boolean => kept.since !== undefined;

/** Space, and the arrows left and right. */
function typed(input: Json): void {
  const bytes = Buffer.from(input["body"], "base64");
  if (bytes[0] !== 0 || bytes.length < 9 || bytes.readUInt32BE(1) === 0) return;
  const key = bytes.readUInt32BE(5);
  if (key === 63) go(now(), !isPlaying());
  if (key === 76 || key === 77) go(now() + (key === 76 ? -10 : 10), isPlaying());
}

async function called(method: string, args: Json): Promise<string | Uint8Array> {
  if (method === "look") {
    const one = ffmpeg([], ["-frames:v", "1"]);
    return new Uint8Array(await new Response(one.stdout).arrayBuffer());
  }
  go(
    method === "seek" ? Number(args["seconds"]) : now(),
    method === "seek" ? isPlaying() : method === "play",
  );
  return "{}";
}

async function answer(message: Json): Promise<void> {
  const { method, args } = message["call"];
  const text = Buffer.from(args.bytes, "base64").toString() || "{}";
  const bytes = encode(await called(method, JSON.parse(text)));
  const format = method === "look" ? "image/jpeg" : "application/json";
  say({ type: "block_result", request: message["request"], answer: { ok: { format, bytes } } });
}

function heard(message: Json): void {
  switch (message["type"]) {
    case "creator_ready": {
      kept.proof = message["proof"];
      keep();
      run = { generation: message["generation"] };
      const announce = { external, flavor: "film", name: basename(file) };
      credit = message["limits"].credit;
      say({ type: "block_announce", ...run, announce });
      say({ type: "list_done", ...run });
      return;
    }
    case "block_announced": {
      const { new: made, known } = message["answer"].ok ?? {};
      const at = made ?? known;
      if (at === undefined) throw new Error(JSON.stringify(message["answer"]));
      run = { ...run, block: at.block.block, run: at.run };
      go(now(), isPlaying());
      return;
    }
    case "credit":
      credit += message["bytes"];
      flush();
      return;
    case "block_watched":
      watched = message["watched"];
      void draw();
      return;
    case "block_resize":
      size = message["size"];
      void draw();
      return;
    case "block_input":
      typed(message["input"]);
      return;
    case "block_read":
    case "block_call":
      void answer(message);
      return;
    case "block_closed":
      say({ type: "block_ended", ...run, outcome: { finished: { ok: true } } });
      process.exitCode = 0;
      process.stdin.destroy();
      return;
    case "creator_refused":
    case "refused":
      console.error(JSON.stringify(message));
  }
}

write(JSON.stringify({ type: "creator_register", declaration, proof: kept.proof }));
for await (const line of createInterface({ input: process.stdin })) heard(JSON.parse(line));
drawing?.kill("SIGKILL");
