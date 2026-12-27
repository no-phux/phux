// The connection: one frame a message, as `docs/protocol.md` has it. It is dialed again when it is lost.

export type Line = {
  opened: () => void;
  /** False: what came is no frame of a server. */
  heard: (frame: Uint8Array) => boolean;
  /** It is gone, and is tried again. */
  lost: (tries: number) => void;
  /** It was never there. */
  refused: () => void;
};

const FIRST_MS = 500;
const LONGEST_MS = 15_000;
/** How long an answer to the first dial may take. */
const DIAL_MS = 15_000;

export class Link {
  #socket: WebSocket | undefined;
  #tries = 0;
  #was: boolean;
  #over = false;
  #timer = 0;

  /** `was`: there was a connection before, so a dial that fails is tried again. */
  constructor(
    readonly url: string,
    readonly secret: string,
    was: boolean,
    readonly line: Line,
  ) {
    this.#was = was;
    const soon = () => {
      if (this.#timer !== 0 && document.visibilityState === "visible") this.dial();
    };
    addEventListener("online", soon);
    document.addEventListener("visibilitychange", soon);
    this.dial();
  }

  dial(): void {
    clearTimeout(this.#timer);
    this.#timer = 0;
    // The secret travels where no log keeps it, and never in an address.
    const socket = new WebSocket(this.url, ["phux.v1", `phux.bearer.${this.secret}`]);
    socket.binaryType = "arraybuffer";
    this.#socket = socket;
    const late = setTimeout(() => socket.close(), DIAL_MS);
    let opened = false;
    socket.addEventListener("open", () => {
      clearTimeout(late);
      opened = true;
      this.#was = true;
      this.line.opened();
    });
    socket.addEventListener("message", (e: MessageEvent<unknown>) => {
      if (this.#socket !== socket) return;
      this.#tries = 0;
      if (!(e.data instanceof ArrayBuffer) || !this.line.heard(new Uint8Array(e.data)))
        socket.close();
    });
    socket.addEventListener("close", () => {
      clearTimeout(late);
      if (this.#over || this.#socket !== socket) return;
      if (!opened && !this.#was) {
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
    this.dial();
    old?.close();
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
    clearTimeout(this.#timer);
    this.#timer = 0;
    this.#socket?.close();
  }
}
