// What a person types, as the bytes that a terminal sends: the client in the module reads those already. Text goes as
// it is, everything else by Kitty's protocol, which leaves nothing to guess.

export type Press = {
  key: string;
  code: string;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  altGraph: boolean;
};

const NAMED: Record<string, number> = {
  Escape: 27,
  Enter: 13,
  Tab: 9,
  Backspace: 127,
  Insert: 57348,
  Delete: 57349,
  ArrowLeft: 57350,
  ArrowRight: 57351,
  ArrowUp: 57352,
  ArrowDown: 57353,
  PageUp: 57354,
  PageDown: 57355,
  Home: 57356,
  End: 57357,
};
for (let n = 1; n <= 12; n++) NAMED[`F${n}`] = 57363 + n;

/** Where a key stands on a US keyboard. */
const PLACES: Record<string, string> = {
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Space: " ",
};

function placeOf(code: string): string | undefined {
  return /^(?:Key|Digit)(.)$/.exec(code)?.[1]?.toLowerCase() ?? PLACES[code];
}

/**
 * The bytes of a key, or none for one that the browser is to have: text comes by itself, once a dead key or an input
 * method is done with it.
 */
export function bytesOf(e: Press, mac: boolean): string | undefined {
  if (e.metaKey) return undefined;
  const ctrl = e.ctrlKey && !e.altGraph;
  // Option writes letters on a Mac.
  const alt = e.altKey && !e.altGraph && !(mac && !ctrl && e.key.length === 1);
  const mods = 1 + (e.shiftKey ? 1 : 0) + (alt ? 2 : 0) + (ctrl ? 4 : 0);
  const named = NAMED[e.key];
  if (named !== undefined) return namedBytes(e.key, named, mods);
  // Copy and paste of the browser on Linux and Windows.
  if (ctrl && e.shiftKey && (e.code === "KeyC" || e.code === "KeyV")) return undefined;
  if (Array.from(e.key).length !== 1 || !(ctrl || alt)) return undefined;
  return `\x1b[${character(e)};${mods}u`;
}

function namedBytes(key: string, number: number, mods: number): string {
  if (mods === 1 && key === "Enter") return "\r";
  if (mods === 1 && key === "Tab") return "\t";
  if (mods === 1 && key === "Backspace") return "\x7f";
  return `\x1b[${number};${mods}u`;
}

/** The key, with Shift, and on a US keyboard: Ctrl+С on a Russian one is Ctrl+C. */
function character(e: Press): string {
  const point = (s: string) => s.codePointAt(0) ?? 0;
  const place = placeOf(e.code);
  const ascii = /^[\x20-\x7e]$/.test(e.key);
  const plain = e.shiftKey && ascii && place !== undefined ? place : e.key.toLowerCase();
  const shifted = plain === e.key ? "" : String(point(e.key));
  const base = place === undefined || place === plain ? "" : `:${point(place)}`;
  return `${point(plain)}${shifted === "" && base === "" ? "" : `:${shifted}`}${base}`;
}

/** A paste as one piece. Nothing in it can end it early. */
export function pasteOf(text: string): string {
  const end = "\x1b[201~";
  // Taking one out can make another of what stood around it.
  let safe = text;
  while (safe.includes(end)) safe = safe.replaceAll(end, "");
  return `\x1b[200~${safe}${end}`;
}

/** A report of the mouse. `button`: 0 left, 1 middle, 2 right, 3 none, 64 and 65 the wheel. */
export function mouseOf(
  kind: "down" | "up" | "move",
  button: number,
  at: { col: number; row: number },
  e: { shiftKey: boolean; altKey: boolean; ctrlKey: boolean },
): string {
  const held = (e.shiftKey ? 4 : 0) + (e.altKey ? 8 : 0) + (e.ctrlKey ? 16 : 0);
  const code = button + held + (kind === "move" ? 32 : 0);
  return `\x1b[<${code};${at.col + 1};${at.row + 1}${kind === "up" ? "m" : "M"}`;
}
