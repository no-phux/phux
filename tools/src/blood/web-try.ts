// Tries `phux web` in Chromium, against a server of its own. CHROME names the browser, or Bun finds one, and CHROME_ARGS
// is what else it needs here, such as `--no-sandbox` where the system forbids browsers their own.
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";

const PATIENCE_MS = 12_000;
const WIDE = { width: 1000, height: 600 };
const PHONE = { width: 390, height: 700 };
/** What a phone on its side has left above its keyboard. */
const SHORT = { width: 800, height: 122 };

/** Waits until `is` gives something, and fails with what was wanted. */
async function until<T>(
  what: string,
  is: () => Promise<T | undefined | false> | T | undefined | false,
): Promise<T> {
  const end = performance.now() + PATIENCE_MS;
  while (performance.now() < end) {
    const found = await is();
    if (found !== undefined && found !== false) return found;
    await Bun.sleep(50);
  }
  throw new Failure(`this did not happen: ${what}`);
}

/** A phux server with nothing of the person's, and what is run against it. */
class Trial {
  readonly home = mkdtempSync(join(tmpdir(), "phux-web-"));
  readonly #env: Record<string, string>;
  readonly #socket: string;
  readonly #running: Bun.Subprocess[] = [];
  server!: Bun.Subprocess;

  constructor(readonly phux: string) {
    const at = (name: string) => join(this.home, name);
    for (const name of ["config", "state", "data", "cache", "run"]) {
      mkdirSync(at(name));
      chmodSync(at(name), 0o700);
    }
    // Whichever shell the person has.
    for (const name of [".bashrc", ".zshrc"]) writeFileSync(at(name), "PS1='$ '\n");
    this.#socket = at("run/phux2.sock");
    this.#env = {
      PATH: "/usr/bin:/bin",
      SHELL: "/bin/bash",
      TERM: "xterm-256color",
      LANG: "C.UTF-8",
      HOME: this.home,
      XDG_CONFIG_HOME: at("config"),
      XDG_STATE_HOME: at("state"),
      XDG_DATA_HOME: at("data"),
      XDG_CACHE_HOME: at("cache"),
      XDG_RUNTIME_DIR: at("run"),
    };
    const page = process.env["PHUX_WEB_PAGE"];
    if (page !== undefined) this.#env["PHUX_WEB_PAGE"] = resolve(page);
  }

  async serve(): Promise<void> {
    this.server = this.#start(["server", "--session", "default"], "ignore");
    await until("the server answers", async () => (await this.run("ls")).code === 0);
  }

  #start(args: string[], out: "ignore" | Bun.TerminalOptions): Bun.Subprocess {
    const argv = [this.phux, ...args, "--socket", this.#socket];
    const env = this.#env;
    const child =
      out === "ignore"
        ? Bun.spawn(argv, { env, stdio: ["ignore", "ignore", "ignore"] })
        : Bun.spawn(argv, { env, terminal: out });
    this.#running.push(child);
    return child;
  }

  async run(...args: string[]): Promise<{ code: number; text: string }> {
    const argv = [this.phux, ...args, "--socket", this.#socket];
    const child = Bun.spawn(argv, { env: this.#env, stdio: ["ignore", "pipe", "ignore"] });
    const text = await new Response(child.stdout).text();
    return { code: await child.exited, text };
  }

  /** `phux web` at a terminal, and the address that it printed. */
  async web(): Promise<{ door: Bun.Subprocess; address: string; said: () => string }> {
    let said = "";
    const words = new TextDecoder();
    const data = (_: unknown, bytes: Uint8Array) => {
      said += words.decode(bytes, { stream: true });
    };
    const door = this.#start(["web", "--no-open"], { cols: 200, rows: 24, data });
    const address = await until(
      "phux web prints an address",
      () => /http:\/\/127\.0\.0\.1:\d+\/#token=[0-9a-f]{64}/.exec(said)?.[0],
    );
    return { door, address, said: () => said };
  }

  /** Whether the terminal shows this, on the server's word. */
  async shows(text: string): Promise<void> {
    await until(`the pane shows ${text}`, async () =>
      (await this.run("snapshot", "@1")).text.includes(text),
    );
  }

  async end(): Promise<void> {
    for (const child of this.#running) child.kill();
    await Promise.all(this.#running.map((child) => child.exited));
    rmSync(this.home, { recursive: true, force: true });
  }
}

/** One page, and what a person sees of it. */
class Tab {
  readonly view: Bun.WebView;

  constructor(size: { width: number; height: number }) {
    const path = process.env["CHROME"];
    // With arguments, even none, it starts a browser of its own. Without, it takes the person's when that can be debugged.
    const argv = (process.env["CHROME_ARGS"] ?? "").split(" ").filter((arg) => arg !== "");
    const own = { type: "chrome" as const, url: false as const, argv };
    const backend = path === undefined ? own : { ...own, path };
    this.view = new Bun.WebView({ ...size, backend });
  }

  /** The page shows this text. */
  sees = (text: string): Promise<void> => this.#has("shows", "#reader", text);

  /** The page says this at its foot. */
  says = (text: string): Promise<void> => this.#has("says", "#says:not([hidden])", text);

  async #has(how: string, where: string, text: string): Promise<void> {
    let there = "";
    const look = async () => {
      there = await this.view.evaluate<string>(
        `document.querySelector(${JSON.stringify(where)})?.textContent ?? ""`,
      );
      return there.includes(text);
    };
    await until(`the page ${how} ${text}`, look).catch(async (why: unknown) => {
      const all = await this.view.evaluate<string>("document.body.innerText");
      throw new Failure(`${String(why)}\nIt has: ${there}\n${all}`);
    });
  }

  text(): Promise<string> {
    return this.view.evaluate<string>("document.querySelector('#reader').textContent");
  }

  async finger(kind: "Start" | "Move" | "End", x: number, y: number): Promise<void> {
    const touchPoints = kind === "End" ? [] : [{ x, y }];
    await this.view.cdp("Input.dispatchTouchEvent", { type: `touch${kind}`, touchPoints });
  }
}

type Sent = { request: { url: string; headers: Record<string, string> } };

/** What a person types arrives, and the secret stays where it belongs. */
async function types(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  const secret = address.slice(address.indexOf("=") + 1);
  using tab = scoped(new Tab(WIDE));
  const { view } = tab;
  await view.navigate("about:blank");
  await view.cdp("Network.enable");
  const sent: string[] = [];
  view.addEventListener<Sent>("Network.requestWillBeSent", (e) =>
    sent.push(JSON.stringify([e.data.request.url, e.data.request.headers])),
  );
  view.addEventListener("Network.webSocketCreated", (e: MessageEvent<{ url: string }>) =>
    sent.push(e.data.url),
  );
  await view.navigate(address);
  await tab.sees("$");
  await view.type("echo typed-$((40+2))");
  await view.press("Enter");
  await tab.sees("typed-42");
  await trial.shows("typed-42");
  if (sent.length < 4) throw new Failure(`the requests were not seen: ${sent.join("\n")}`);
  if (sent.some((one) => one.includes(secret))) throw new Failure("a request held the secret");
  const kept = await view.evaluate<string>(
    "JSON.stringify([location.href, history.state, document.cookie, {...localStorage}, {...sessionStorage}, document.documentElement.outerHTML])",
  );
  if (kept.includes(secret)) throw new Failure("the page kept the secret where others look");
  await view.goBack();
  await view.goForward();
  await tab.says("The secret part of the link is missing");
  door.kill("SIGINT");
  if ((await door.exited) !== 0) throw new Failure("phux web did not end well");
  const gone = await fetch(new URL("/", address)).catch(() => undefined);
  if (gone !== undefined) throw new Failure("something listens after phux web ended");
}

/** A second page takes the place of the first, which can take it back. */
async function one(trial: Trial): Promise<void> {
  const { address, door, said } = await trial.web();
  using first = scoped(new Tab(WIDE));
  await first.view.navigate(address);
  await first.sees("typed-42");
  using second = scoped(new Tab(WIDE));
  await second.view.navigate(address);
  await second.sees("typed-42");
  await first.says("Another page shows phux now.");
  await until("the terminal says so", () => said().includes("another page was opened"));
  await first.view.click("#says button");
  await second.says("Another page shows phux now.");
  await first.view.click("#screen");
  await first.view.type("echo back-$((1+1))");
  await first.view.press("Enter");
  await first.sees("back-2");
  door.kill("SIGINT");
  await door.exited;
}

/** What the keys do is listed: in the box after the prefix, and on the help page. */
async function keys(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(WIDE));
  const { view } = tab;
  await view.navigate(address);
  await tab.sees("$");
  const prefix = () => view.press("a", { modifiers: ["Control"] });
  const listed = async () => {
    await tab.sees("New tab");
    await view.press("Escape");
    await until("the list is away", async () => !(await tab.text()).includes("New tab"));
  };
  await prefix();
  await listed();
  // No key opens the help page by itself.
  await prefix();
  await view.type("?");
  await tab.sees("Type to filter");
  await view.type("Show help");
  await tab.sees("1 of 1");
  await view.press("Enter");
  await tab.sees("Keys · C-a");
  await listed();
  door.kill("SIGINT");
  await door.exited;
}

/** What a command asks of the server is shown when the answer comes, and what only phux can do is said. */
async function answers(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(WIDE));
  const { view } = tab;
  await view.navigate(address);
  await tab.sees("$");
  const command = async (name: string) => {
    await view.press("a", { modifiers: ["Control"] });
    await view.type(":");
    await tab.sees("Type to filter");
    await view.type(name);
    await tab.sees("1 of 1");
    await view.press("Enter");
  };
  const away = async (text: string) => {
    await view.press("Escape");
    await until(`${text} is away`, async () => !(await tab.text()).includes(text));
  };
  await view.type("echo needle-$((40+2))");
  await view.press("Enter");
  await tab.sees("needle-42");
  const find = async (text: string, found: string) => {
    await command("Find in all panes");
    await until("the question is asked", async () => !(await tab.text()).includes("1 of 1"));
    await view.type(text);
    await view.press("Enter");
    await tab.sees(found);
  };
  await find("nowhere-at-all", 'No pane shows "nowhere-at-all".');
  await find("needle-42", '"needle-42" in all panes');
  await away("in all panes");
  await command("New tab in folder");
  await tab.sees("Open a new tab here");
  await away("Open a new tab here");
  await command("Getting started");
  await tab.sees("Your session is live");
  await away("Your session is live");
  // The page has no phux to ask, and no box waits for one.
  await command("Approvals");
  await tab.sees("This needs phux itself");
  if ((await tab.text()).includes("Asking the server"))
    throw new Failure("a box waits for an answer that never comes");
  door.kill("SIGINT");
  await door.exited;
}

/** On a phone: a tap opens the keyboard, a finger scrolls, and the row has the keys that a phone lacks. */
async function touches(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(PHONE));
  const { view } = tab;
  await view.navigate("about:blank");
  await view.cdp("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  await view.cdp("Emulation.setDeviceMetricsOverride", {
    ...PHONE,
    deviceScaleFactor: 2,
    mobile: true,
  });
  await view.navigate(address);
  await tab.sees("$");
  await view.evaluate("document.activeElement.blur()");
  await tab.finger("Start", 200, 300);
  await tab.finger("End", 200, 300);
  await until("a tap opens the keyboard", () =>
    view.evaluate<boolean>("document.activeElement.id === 'keys'"),
  );
  await view.type("seq -f line-%g 200");
  await view.press("Enter");
  await tab.sees("line-200");
  await tab.finger("Start", 200, 200);
  for (let y = 220; y <= 560; y += 20) await tab.finger("Move", 200, y);
  await tab.finger("End", 200, 560);
  // The text went as far as the finger did: some twenty lines, and the last ones are out of sight.
  await tab.sees("line-160");
  await until("the end is out of sight", async () => !(await tab.text()).includes("line-200"));
  await view.type("sleep 100");
  await view.press("Enter");
  await view.click("#row button[aria-label^='Control']");
  await view.type("c");
  await tab.sees("^C");
  door.kill("SIGINT");
  await door.exited;
}

/** A program's picture arrives whole, also one of more pixels than the module hands out at a time. */
async function pictures(trial: Trial): Promise<void> {
  const [width, height, ink] = [700, 400, [200, 40, 90, 255]];
  const pixels = Buffer.alloc(width * height * 4, Buffer.from(ink)).toString("base64");
  const pieces = pixels.match(/.{1,4096}/g) ?? [];
  const said = pieces.map((piece, at) => {
    const head = at === 0 ? `a=T,f=32,s=${width},v=${height},i=7,q=2,C=1,` : "";
    return `\x1b_G${head}m=${at + 1 < pieces.length ? 1 : 0};${piece}\x1b\\`;
  });
  writeFileSync(join(trial.home, "picture"), said.join(""));
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(WIDE));
  await tab.view.navigate(address);
  await tab.sees("$");
  await tab.view.type("clear; cat ~/picture");
  await tab.view.press("Enter");
  const inked = `[...document.querySelectorAll("canvas")].some((canvas) => {
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    let n = 0;
    for (let i = 0; i < data.length; i += 4)
      if (data[i] === ${ink[0]} && data[i + 1] === ${ink[1]} && data[i + 2] === ${ink[2]}) n++;
    return n === ${width * height};
  })`;
  await until("the page shows all of the picture", () => tab.view.evaluate<boolean>(inked));
  await tab.view.type("clear");
  await tab.view.press("Enter");
  // Else phux web may end before the Enter is through, and the next check finds "clear" at the prompt.
  await until("the picture is gone", async () => !(await tab.view.evaluate<boolean>(inked)));
  door.kill("SIGINT");
  await door.exited;
}

/** A page of a few rows is for the pane with the keyboard, and one with room shows all again. */
async function short(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(WIDE));
  const { view } = tab;
  const size = (to: { width: number; height: number }) =>
    view.cdp("Emulation.setDeviceMetricsOverride", { ...to, deviceScaleFactor: 1, mobile: true });
  await view.navigate("about:blank");
  await view.cdp("Emulation.setTouchEmulationEnabled", { enabled: true });
  await view.cdp("Emulation.setEmulatedMedia", {
    features: [{ name: "pointer", value: "coarse" }],
  });
  await size(WIDE);
  await view.navigate(address);
  await tab.sees("line-200");
  await view.click("#row button[aria-label^='Control']");
  await view.type("a");
  await view.type("-");
  await until("both panes show", async () => ((await tab.text()).match(/\$/g) ?? []).length > 1);
  await size(SHORT);
  await until("the other pane is away", async () => !(await tab.text()).includes("line-200"));
  await view.type("echo lower-$((40 + 2))");
  await view.press("Enter");
  await tab.sees("lower-42");
  await size(WIDE);
  await tab.sees("line-200");
  await view.type("exit");
  await view.press("Enter");
  await until("the lower pane is away", async () => !(await tab.text()).includes("lower-42"));
  door.kill("SIGINT");
  await door.exited;
}

/** The server goes and comes back, and the page with it. */
async function returns(trial: Trial): Promise<void> {
  const { address, door } = await trial.web();
  using tab = scoped(new Tab(WIDE));
  await tab.view.navigate(address);
  await tab.sees("line-200");
  // One that crashed says nothing. The page keeps what it showed, and is back by itself.
  trial.server.kill("SIGKILL");
  await trial.server.exited;
  await tab.sees("the connection is gone");
  await tab.sees("line-200");
  // The shell that this is for is gone, and the next one gets none of it.
  await tab.view.type("echo lost-$((2+3))");
  await tab.view.press("Enter");
  await trial.serve();
  await tab.sees("Some of what you typed did not arrive");
  await until("the page is back", async () => !(await tab.text()).includes("connection is gone"));
  if ((await trial.run("snapshot", "@1")).text.includes("lost-"))
    throw new Failure("what was typed for a program that is gone ran");
  // One that was told to end says so, and the person decides.
  trial.server.kill();
  await trial.server.exited;
  await tab.says("the server is shutting down");
  // Nobody sees this, so it never runs. What follows the click waits for the connection.
  await tab.view.type("echo unseen-$((2+3))");
  await tab.view.press("Enter");
  await trial.serve();
  await tab.view.click("#says button");
  await tab.view.type("echo here-$((2+3))");
  await tab.view.press("Enter");
  await tab.sees("here-5");
  if ((await tab.text()).includes("unseen-"))
    throw new Failure("what was typed while detached ran");
  door.kill("SIGINT");
  await door.exited;
}

function scoped(tab: Tab): Tab & Disposable {
  return Object.assign(tab, { [Symbol.dispose]: () => tab.view.close() });
}

/** Runs all of it with this phux. */
export async function webTry(phux: string): Promise<number> {
  const trial = new Trial(resolve(phux));
  try {
    await trial.serve();
    for (const [name, run] of Object.entries({
      types,
      one,
      keys,
      answers,
      pictures,
      touches,
      short,
      returns,
    })) {
      await run(trial);
      status("ok", name);
    }
  } finally {
    Bun.WebView.closeAll();
    await trial.end();
  }
  return 0;
}
