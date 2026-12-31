// The ordinary client gets a frame channel to one already selected computer.
// Neither the web address nor the page can select a target or import an invite.
export function aimOf() {
  return { url: "", secret: "", ticket: "", session: "", shared: false, watches: false };
}

// What it says without a connection. There is no link here, and no browser to ask.
export const mayReachLocal = () => Promise.resolve(undefined);
export const whatItWaitsFor = () => "Connecting.";
export const whyNot = () => refused ? "The server refused this phone. Pair it again." :
  "No connection. The computer may be off, or phux may not be running on it. If it no longer knows this phone, pair again.";

/** What `link.ts` does not dial again after. */
const REFUSED = 4003;
/** The last connection was refused, not lost. */
let refused = false;
let active: Socket | undefined;
let port: MessagePort | undefined;
let serial = 0;

export class Socket extends EventTarget {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  readyState = Socket.CONNECTING;
  readonly id = ++serial;

  constructor() {
    super();
    active = this;
    refused = false;
    port?.postMessage(`${this.id}:dial`);
  }

  receive(data: string) {
    if (data === "closed") return this.close();
    if (data === "refused") {
      refused = true;
      return this.close(REFUSED);
    }
    if (data === "open") {
      this.readyState = Socket.OPEN;
      this.dispatchEvent(new Event("open"));
      return;
    }
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    this.dispatchEvent(new MessageEvent("message", { data: bytes.buffer }));
    port?.postMessage(`${this.id}:next`);
  }

  send(frame: Uint8Array) {
    let text = "";
    for (let at = 0; at < frame.length; at += 8192)
      text += String.fromCharCode(...frame.subarray(at, at + 8192));
    port?.postMessage(`${this.id}:${btoa(text)}`);
  }

  close(code = 1000) {
    if (this.readyState === 3) return;
    this.readyState = 3;
    if (active === this) active = undefined;
    port?.postMessage(`${this.id}:close`);
    this.dispatchEvent(new CloseEvent("close", { code }));
  }
}

if (typeof window !== "undefined") window.addEventListener("message", (event) => {
  if (port || event.data !== "way" || event.ports.length !== 1) return;
  port = event.ports[0]!;
  port.onmessage = ({ data }: MessageEvent<string>) => {
    const prefix = `${active?.id}:`;
    if (data.startsWith(prefix)) active?.receive(data.slice(prefix.length));
  };
  if (active) port.postMessage(`${active.id}:dial`);
});
