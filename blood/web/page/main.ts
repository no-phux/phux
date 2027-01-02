// phux in a browser's tab. The client is the one of the terminal, in WebAssembly; this page gives it a connection, a
// keyboard and a canvas.
import { aimOf, type Aim } from "./address.ts";
import { DARK, LIGHT, Painter, rowsIn } from "./draw.ts";
import { letIn, tabOf } from "./guest.ts";
import { Link, type Line } from "./link.ts";
import { ELSEWHERE, ENDED, GREETED, load, MORE, WATCHES, type Client } from "./module.ts";
import { Pictures } from "./pictures.ts";
import { listen } from "./pointer.ts";
import { mayReachLocal, whatItWaitsFor, whyNot } from "./refused.ts";
import { toldIn } from "./told.ts";
import { keyboard, typing } from "./typing.ts";

// Before anything else: the secret stays in no address, no history and no bookmark.
const tab = tabOf();
const aim = aimOf(location.href, tab);
history.replaceState(null, "", location.pathname + location.search);

const LETTERS = 14;

function find<T extends HTMLElement>(id: string, kind: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof kind)) throw new Error(`the page lacks ${id}`);
  return found;
}

const screen = find("screen", HTMLElement);
const [below, text, above] = ["below", "text", "above"].map((id) =>
  find(id, HTMLCanvasElement),
) as [HTMLCanvasElement, HTMLCanvasElement, HTMLCanvasElement];
const field = find("keys", HTMLTextAreaElement);
const reader = find("reader", HTMLElement);
const says = find("says", HTMLElement);
// Its button leaves the keyboard with the terminal, as those of the row do.
says.addEventListener("pointerdown", (e) => {
  if (e.target instanceof HTMLButtonElement) e.preventDefault();
});

/** Says something at the foot of the page, with one thing to do about it. */
function say(words: string, label: string, act: () => void): void {
  const [p, button] = [says.querySelector("p"), says.querySelector("button")];
  if (p === null || button === null) return;
  p.textContent = words;
  button.textContent = label;
  button.onclick = () => {
    says.hidden = true;
    act();
  };
  says.hidden = false;
}

function start(aim: Aim, client: Client): void {
  const painter = new Painter(text);
  const pictures = new Pictures(below, above, painter);
  const light = matchMedia("(prefers-color-scheme: light)");
  let allowed: boolean | undefined;
  let [motion, asked, timer, over] = [false, false, 0, false];

  const soon = () => {
    if (asked || over) return;
    asked = true;
    // A page in the background gets no frames, and its server still wants answers.
    if (document.visibilityState === "visible") requestAnimationFrame(round);
    else setTimeout(round, 100);
  };
  const measure = () => {
    const dots = devicePixelRatio;
    painter.measure(Math.round(LETTERS * dots), dots, light.matches ? LIGHT : DARK);
    const [width, height] = [
      Math.floor(screen.clientWidth * dots),
      Math.floor(screen.clientHeight * dots),
    ];
    for (const canvas of [below, text, above]) {
      canvas.width = width;
      canvas.height = height;
      canvas.style.width = `${width / dots}px`;
      canvas.style.height = `${height / dots}px`;
    }
    painter.forget();
    return {
      cols: Math.max(1, Math.floor(width / painter.width)),
      rows: Math.max(1, Math.floor(height / painter.height)),
    };
  };
  const fit = () => {
    const { cols, rows } = measure();
    client.resize(cols, rows, painter.width, painter.height);
    pictures.draw();
    soon();
  };
  const type = (bytes: string) => {
    if (over) {
      // Nobody sees what is typed at a page that is detached, so it must not run at the next connection. Once the
      // person asked for that one it is meant for it, and a command must not lose its first letters.
      if (link.dials) early += bytes;
      return;
    }
    client.type(bytes);
    // A key leaves at once and waits for no frame.
    round();
  };

  const line: Line = {
    opened() {
      if (waits) says.hidden = true;
      waits = false;
      letIn(aim, tab);
      if (greeted) client.again(over);
      greeted = true;
      over = false;
      if (early !== "") client.type(early);
      early = "";
      round();
    },
    ask() {
      client.ask();
      round();
    },
    heard(frame) {
      const fine = client.hear(frame);
      soon();
      return fine;
    },
    lost(tries) {
      client.lost(tries);
      soon();
    },
    replaced() {
      over = true;
      say("Another page shows phux now.", "Show it here", dial);
    },
    waits() {
      const tell = (local?: PermissionState) => {
        if (!link.dials) return;
        waits = true;
        say(whatItWaitsFor(local), "OK", () => {});
      };
      mayReachLocal().then(tell, () => tell());
    },
    refused() {
      waits = false;
      over = true;
      early = "";
      const tell = (local?: PermissionState) =>
        say(whyNot(local, aim.ticket !== ""), "Try again", dial);
      mayReachLocal().then(tell, () => tell());
    },
  };
  let link: Link;
  let greeted = false;
  /** What was typed since the person asked to connect again. */
  let early = "";
  /** What the page says is that it waits. */
  let waits = false;
  /** One that is over stays so until the new connection stands, and says so when there is none. */
  function dial(): void {
    link = new Link(aim, greeted && !over, line);
  }

  function round(): void {
    asked = false;
    if (over) return;
    clearTimeout(timer);
    const state = client.step();
    // What is said before there is a connection waits for it.
    if (link.stands) link.send(client.take("send"));
    show();
    if (state & ENDED) return end(client.words("why"));
    if (state & ELSEWHERE) link.anew();
    if (state & GREETED) allow((state & WATCHES) === 0);
    if (state & MORE) soon();
    else timer = window.setTimeout(soon, client.wait());
  }

  function end(why: string): void {
    over = true;
    link.end();
    // Which of these it was, a guest is not told.
    if (aim.shared && why.startsWith("detached: "))
      return say(
        "There is nothing more to see: the link is over, or what it showed has ended.",
        "Try again",
        dial,
      );
    say(
      why === ""
        ? "Detached. Everything on the computer goes on."
        : `${why.slice(0, 1).toUpperCase()}${why.slice(1)}.`,
      "Connect again",
      dial,
    );
  }

  function show(): void {
    const cells = client.take("cells");
    if (cells.length > 0) {
      const rows = rowsIn(cells);
      painter.paint(rows);
      read(
        rows.rows,
        rows.changed.map((row) => row.y),
      );
      const at = painter.cursor;
      // An input method opens where the text goes.
      if (at !== undefined)
        field.style.translate = `${(at.col * painter.width) / devicePixelRatio}px ${(at.row * painter.height) / devicePixelRatio}px`;
    }
    for (const said of toldIn(client.words("told"))) {
      if (said.is === "picture") pictures.take(said);
      else if (said.is === "motion") motion = said.on;
      else if (said.is === "copy") copy(said.text);
    }
    const page = client.words("opens");
    if (page !== "")
      say(`Open ${page} ?`, "Open", () => window.open(page, "_blank", "noopener,noreferrer"));
  }

  /** For a screen reader, each row a line of its own, so that only what is new is read. */
  function read(count: number, ys: number[]): void {
    while (reader.childElementCount > count) reader.lastElementChild?.remove();
    while (reader.childElementCount < count) reader.append(document.createElement("div"));
    for (const y of ys) {
      const line = reader.children[y];
      if (line !== undefined && line.textContent !== painter.textOf(y))
        line.textContent = painter.textOf(y);
    }
  }

  const wanted = keyboard(field);
  const { cols, rows } = measure();
  client.open(cols, rows, aim);
  if (light.matches) client.colors(true);
  dial();
  fit();
  light.addEventListener("change", () => {
    client.colors(light.matches);
    fit();
  });
  new ResizeObserver(fit).observe(screen);
  const rest = listen(screen, {
    cellAt(x, y) {
      const box = screen.getBoundingClientRect();
      const at = (way: number, size: number, most: number) =>
        Math.min(Math.max(0, Math.floor((way * devicePixelRatio) / size)), most - 1);
      return {
        col: at(x - box.left, painter.width, Math.floor(text.width / painter.width)),
        row: at(y - box.top, painter.height, Math.floor(text.height / painter.height)),
      };
    },
    height: () => painter.height / devicePixelRatio,
    type,
    motion: () => motion,
    tapped: () => {
      if (!field.hidden) wanted();
    },
  });
  const row = find("row", HTMLElement);
  typing(field, row, (bytes) => {
    rest();
    type(bytes);
  });
  allow(!aim.watches && !aim.shared);

  /** Whether anything can be typed. By a link only the server knows it. */
  function allow(types: boolean): void {
    if (allowed === types) return;
    allowed = types;
    field.hidden = !types;
    row.hidden = !types || !matchMedia("(pointer: coarse)").matches;
    if (types) field.focus({ preventScroll: true });
  }
}

function copy(words: string): void {
  // A browser allows it only soon after a click or a key.
  navigator.clipboard
    .writeText(words)
    .catch(() =>
      say(
        "A program wants to copy a text for you.",
        "Copy",
        () => void navigator.clipboard.writeText(words),
      ),
    );
}

if (typeof aim === "string") say(aim, "OK", () => undefined);
else {
  void Promise.all([
    load(new URL("phux.wasm", import.meta.url)),
    document.fonts.load('14px "Paper Mono"'),
  ]).then(
    ([client]) => {
      if (aim.ticket === "") return start(aim, client);
      // A program that looks at links must not use up this one, so it takes a person.
      say(
        `You are invited to phux on ${new URL(aim.url).host}. The link works once, and then for this tab until you close it.`,
        "Come in",
        () => start(aim, client),
      );
    },
    () => say("phux could not be loaded.", "Try again", () => location.reload()),
  );
}
