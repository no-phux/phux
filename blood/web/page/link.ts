// The connection: one frame a message, as `docs/protocol.md` has it. It is dialed again when it is lost.

import type { Aim } from "./address.ts";
import { carriers } from "./guest.ts";

export type Line = {
  opened: () => void;
  /** The server is to say something, whatever it is. */
  ask: () => void;
  /** False: what came is no frame of a server. */
  heard: (frame: Uint8Array) => boolean;
  /** It is gone, and is tried again. */
  lost: (tries: number) => void;
  /** Another page took its place. */
  replaced: () => void;
  /** The first dial has no answer yet. */
  waits: () => void;
  /** It was never there, or does not take this device. */
  refused: () => void;
};

const FIRST_MS = 500;
/** What `phux web` closes a page with when another one is open. */
const REPLACED = 4001;
/** What the Android app closes a page with when the computer no longer takes the phone. */
const REFUSED = 4003;
/** How long a server may take to say that it is there. */
const ANSWER_MS = 4000;
const LONGEST_MS = 15_000;
/** How long an answer to the first dial may take. */
const DIAL_MS = 15_000;
/** How long the page stays empty before it says that it waits for that. */
const QUIET_MS = 1500;

export class Link {
  #socket: WebSocket | undefined;
  #tries = 0;
  #was: boolean;
  #over = false;
  #timer = 0;
  /** Runs while the server owes an answer. */
  #owes = 0;
  readonly #ends = new AbortController();

  /** `was`: there was a connection before, so a dial that fails is tried again. */
  constructor(
    readonly aim: Aim,
    was: boolean,
    readonly line: Line,
  ) {
    this.#was = was;
    const wake = () => {
      if (document.visibilityState === "visible") this.#wake();
    };
    const { signal } = this.#ends;
    addEventListener("online", wake, { signal });
    document.addEventListener("visibilitychange", wake, { signal });
    this.dial();
  }

  /** A phone that slept, or changed its network, may hold a connection that is long gone, and nobody told it. */
  #wake(): void {
    if (this.#timer !== 0) return this.dial();
    if (!this.stands || this.#owes !== 0) return;
    this.#owes = window.setTimeout(() => this.anew(), ANSWER_MS);
    this.line.ask();
  }

  #answered(): void {
    clearTimeout(this.#owes);
    this.#owes = 0;
  }

  dial(): void {
    this.#answered();
    clearTimeout(this.#timer);
    this.#timer = 0;
    // The secret travels where no log keeps it, and never in an address.
    const socket = new WebSocket(this.aim.url, carriers(this.aim));
    socket.binaryType = "arraybuffer";
    this.#socket = socket;
    const late = setTimeout(() => socket.close(), DIAL_MS);
    const quiet = setTimeout(() => {
      if (!this.#was && this.#socket === socket) this.line.waits();
    }, QUIET_MS);
    let opened = false;
    socket.addEventListener("open", () => {
      clearTimeout(late);
      clearTimeout(quiet);
      opened = true;
      this.#was = true;
      this.line.opened();
    });
    socket.addEventListener("message", (e: MessageEvent<unknown>) => {
      if (this.#socket !== socket) return;
      this.#tries = 0;
      this.#answered();
      if (!(e.data instanceof ArrayBuffer) || !this.line.heard(new Uint8Array(e.data)))
        socket.close();
    });
    socket.addEventListener("close", (e) => {
      clearTimeout(late);
      clearTimeout(quiet);
      if (this.#over || this.#socket !== socket) return;
      if (e.code === REPLACED) {
        this.end();
        this.line.replaced();
      } else if (e.code === REFUSED || (!opened && !this.#was)) {
        this.end();
        this.line.refused();
      } else this.#later();
    });
  }

  #later(): void {
    this.#tries++;
    this.line.lost(this.#tries);
    const pause = Math.min(FIRST_MS * 2 ** (this.#tries - 1), LONGEST_MS);
    this.#timer = window.setTimeout(() => this.dial(), pause * (0.75 + Math.random() / 2));
  }

  /** Leaves this connection for a new one. */
  anew(): void {
    const old = this.#socket;
    // That one is new already.
    if (old?.readyState === WebSocket.CONNECTING) return;
    this.dial();
    old?.close();
  }

  get dials(): boolean {
    return this.#socket?.readyState === WebSocket.CONNECTING;
  }

  get stands(): boolean {
    return this.#socket?.readyState === WebSocket.OPEN;
  }

  /** Sends whole frames, each as a message of its own. */
  send(frames: Uint8Array): void {
    const socket = this.#socket;
    if (socket?.readyState !== WebSocket.OPEN) return;
    const view = new DataView(frames.buffer, frames.byteOffset, frames.byteLength);
    for (let at = 0; at < frames.length;) {
      const size = 4 + view.getUint32(at);
      socket.send(frames.slice(at, at + size));
      at += size;
    }
  }

  end(): void {
    this.#over = true;
    this.#ends.abort();
    this.#answered();
    clearTimeout(this.#timer);
    this.#timer = 0;
    this.#socket?.close();
  }
}
