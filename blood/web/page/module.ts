// The client in WebAssembly (`blood/web/web.blood`), as calls with bytes.

type Exports = {
  memory: WebAssembly.Memory;
  __wasm_call_ctors?: () => void;
  blood_alloc: (size: number, align: number) => number;
  blood_free: (at: number, size: number) => void;
  phux_open: (
    cols: number,
    rows: number,
    seed: number,
    seedLen: number,
    name: number,
    nameLen: number,
    comes: number,
    now: bigint,
  ) => bigint;
  phux_hear: (tab: bigint, at: number, size: number, now: bigint) => number;
  phux_type: (tab: bigint, at: number, size: number, now: bigint) => void;
  phux_resize: (tab: bigint, cols: number, rows: number, width: number, height: number) => void;
  phux_colors: (tab: bigint, light: number) => void;
  phux_ask: (tab: bigint) => void;
  phux_lost: (tab: bigint, tries: number) => void;
  phux_again: (tab: bigint, seed: number, seedLen: number, asked: number, now: bigint) => void;
  phux_step: (tab: bigint, now: bigint, seconds: bigint) => number;
  phux_wait: (tab: bigint, now: bigint) => number;
  phux_size: (tab: bigint, which: number) => number;
  phux_take: (tab: bigint, which: number, at: number, size: number) => void;
};

const TO_LOOK = 1;
const BY_LINK = 2;
export const ENDED = 1;
export const ELSEWHERE = 2;
export const MORE = 4;
export const PLACED = 8;
/** The server has greeted, and what `WATCHES` says holds. */
export const GREETED = 16;
export const WATCHES = 32;
export type Out = "send" | "cells" | "told" | "opens" | "why";
const OUTS: Out[] = ["send", "cells", "told", "opens", "why"];

const utf8 = new TextEncoder();
const now = () => BigInt(Math.round(performance.now() * 1e6)) + 1n;
const seed = () => crypto.getRandomValues(new Uint8Array(12));

export class Client {
  readonly #x: Exports;
  #tab = 0n;

  constructor(instance: WebAssembly.Instance) {
    this.#x = instance.exports as unknown as Exports;
    this.#x.__wasm_call_ctors?.();
  }

  open(
    cols: number,
    rows: number,
    aim: { session: string; watches: boolean; shared: boolean },
  ): void {
    this.#tab = this.#lend(seed(), (s, n) =>
      this.#lend(utf8.encode(aim.session), (at, size) =>
        this.#x.phux_open(
          cols,
          rows,
          s,
          n,
          at,
          size,
          aim.watches ? TO_LOOK : aim.shared ? BY_LINK : 0,
          now(),
        ),
      ),
    );
  }

  /** False: the server said what no server says. */
  hear(frame: Uint8Array): boolean {
    return this.#lend(frame, (at, size) => this.#x.phux_hear(this.#tab, at, size, now()) !== 0);
  }

  type(text: string): void {
    this.#lend(utf8.encode(text), (at, size) => this.#x.phux_type(this.#tab, at, size, now()));
  }

  resize(cols: number, rows: number, width: number, height: number): void {
    this.#x.phux_resize(this.#tab, cols, rows, width, height);
  }

  colors(light: boolean): void {
    this.#x.phux_colors(this.#tab, Number(light));
  }

  lost(tries: number): void {
    this.#x.phux_lost(this.#tab, tries);
  }

  /** Has the server say something. */
  ask(): void {
    this.#x.phux_ask(this.#tab);
  }

  /** `asked`: the page was over, and the person wanted it back. */
  again(asked: boolean): void {
    this.#lend(seed(), (at, size) => this.#x.phux_again(this.#tab, at, size, Number(asked), now()));
  }

  step(): number {
    const wall = new Date();
    const local = Math.floor(wall.getTime() / 1000) - wall.getTimezoneOffset() * 60;
    return this.#x.phux_step(this.#tab, now(), BigInt(local));
  }

  wait(): number {
    return this.#x.phux_wait(this.#tab, now());
  }

  take(out: Out): Uint8Array {
    const which = OUTS.indexOf(out);
    const size = this.#x.phux_size(this.#tab, which);
    if (size === 0) return new Uint8Array();
    const at = this.#x.blood_alloc(size, 16);
    this.#x.phux_take(this.#tab, which, at, size);
    const bytes = new Uint8Array(this.#x.memory.buffer, at, size).slice();
    this.#x.blood_free(at, size);
    return bytes;
  }

  words(out: Out): string {
    return new TextDecoder().decode(this.take(out));
  }

  #lend<T>(bytes: Uint8Array, use: (at: number, size: number) => T): T {
    const size = Math.max(bytes.length, 1);
    const at = this.#x.blood_alloc(size, 16);
    // The memory may have moved for it.
    new Uint8Array(this.#x.memory.buffer, at, bytes.length).set(bytes);
    try {
      return use(at, bytes.length);
    } finally {
      this.#x.blood_free(at, size);
    }
  }
}

export async function load(url: URL): Promise<Client> {
  const { instance } = await WebAssembly.instantiateStreaming(fetch(url, { credentials: "omit" }));
  return new Client(instance);
}
