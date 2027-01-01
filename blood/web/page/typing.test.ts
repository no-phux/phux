import { afterEach, beforeEach, expect, test } from "bun:test";
import { typing } from "./typing.ts";

/** A text field with the caret at its end, as far as `typing` uses one. */
class Field extends EventTarget {
  value = "";
  /** How often a script wrote the caret, which an input method takes as a move. */
  moves = 0;
  setSelectionRange() {
    this.moves++;
  }
}
class Button extends EventTarget {
  #said = new Map<string, string>();
  getAttribute = (name: string) => this.#said.get(name) ?? null;
  setAttribute = (name: string, value: string) => void this.#said.set(name, value);
}

let field: Field;
let buttons: Button[];
let typed: string;
const before = Object.getOwnPropertyDescriptor(globalThis, "document");
const listening = globalThis.addEventListener;
let touch: () => void;

beforeEach(() => {
  [field, buttons, typed] = [new Field(), [], ""];
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    value: { createElement: () => new Button() },
  });
  globalThis.addEventListener = ((name: string, does: () => void) => {
    if (name === "pointerdown") touch = does;
  }) as typeof globalThis.addEventListener;
  const row = { append: (button: Button) => void buttons.push(button) };
  typing(
    field as unknown as HTMLTextAreaElement,
    row as unknown as HTMLElement,
    (bytes) => void (typed += bytes),
  );
});
afterEach(() => {
  globalThis.addEventListener = listening;
  if (before === undefined) Reflect.deleteProperty(globalThis, "document");
  else Object.defineProperty(globalThis, "document", before);
});

const fire = (name: string, more: object = {}) => {
  const e = Object.assign(new Event(name, { cancelable: true }), more);
  field.dispatchEvent(e);
  return !e.defaultPrevented;
};
const keydown = (key: string, more: object = {}) =>
  fire("keydown", { key, code: "", keyCode: 0, getModifierState: () => false, ...more });
/** The field without its last COUNT characters, by the browser. */
const erase = (count = 1) => {
  if (!fire("beforeinput", { inputType: "deleteContentBackward" })) return;
  field.value = field.value.slice(0, -count);
  fire("input", { data: null });
};
const insert = (data: string) => {
  if (!fire("beforeinput", { inputType: "insertText", data })) return;
  field.value += data;
  fire("input", { data });
};
/**
 * A letter of the Korean keyboard of an iPhone. It has no composition: it reads the syllable before the caret, takes
 * it out and writes what it became. WRITES says what that is for what stands there.
 */
const jamo = (letter: string, writes: Record<string, string>) => {
  if (!keydown(letter)) return;
  const old = Object.keys(writes).find((was) => was !== "" && field.value.endsWith(was));
  if (old === undefined) return insert(letter);
  erase(old.length);
  insert(writes[old] ?? "");
};
/** What stands in a terminal after the bytes. */
const shown = () => {
  const line: string[] = [];
  for (const one of typed) {
    if (one === "\x7f") line.pop();
    else line.push(one);
  }
  return line.join("");
};
const hanguk = () => {
  jamo("ㅎ", {});
  jamo("ㅏ", { ㅎ: "하" });
  jamo("ㄴ", { 하: "한" });
  jamo("ㄱ", {});
  jamo("ㅜ", { ㄱ: "구" });
  jamo("ㄱ", { 구: "국" });
};

test("an iPhone's Korean keyboard writes whole syllables", () => {
  hanguk();
  expect(shown()).toBe("한국");
  jamo("ㅇ", {});
  jamo("ㅓ", { ㅇ: "어" });
  insert(" ");
  jamo("ㄷ", {});
  jamo("ㅏ", { ㄷ: "다" });
  jamo("ㄹ", { 다: "달" });
  jamo("ㄱ", { 달: "닭" });
  expect(shown()).toBe("한국어 닭");
  // Before a vowel the last consonant goes on to the next syllable.
  jamo("ㅣ", { 닭: "달기" });
  expect(shown()).toBe("한국어 달기");
});

test("a Backspace takes a letter out of the syllable, and then what stood before", () => {
  insert("a");
  hanguk();
  const back = (writes: string) => {
    if (!keydown("Backspace", { keyCode: 8 })) return;
    erase();
    if (writes !== "") insert(writes);
  };
  back("구");
  expect(shown()).toBe("a한구");
  back("ㄱ");
  back("");
  back("");
  expect(shown()).toBe("a");
  back("");
  expect(shown()).toBe("");
});

test("what was typed before the cursor could move is not changed any more", () => {
  for (const moves of [() => keydown("ArrowLeft"), () => touch(), () => fire("blur")]) {
    insert("하");
    moves();
    typed = "";
    jamo("ㄴ", { 하: "한" });
    expect(typed).toBe("ㄴ");
    touch();
  }
});

const compose = (data: string, over = "") => {
  if (over !== "") fire("compositionstart", { data: over });
  field.value = field.value.slice(0, field.value.length - over.length) + data;
  fire("input", { data, isComposing: true });
};
const composed = (data: string) => fire("compositionend", { data });

test("Android's Korean keyboard keeps its field while syllables follow each other", () => {
  const moves = field.moves;
  fire("compositionstart", { data: "" });
  let was = "";
  const letter = (now: string) => {
    field.value = field.value.slice(0, field.value.length - was.length) + now;
    was = now;
    fire("input", { data: now, isComposing: true });
  };
  for (const now of ["ㅎ", "하", "한"]) letter(now);
  expect(typed).toBe("");
  // ㅏ takes the ㄴ along: 하 is done, and 나 is composed.
  letter("하");
  composed("하");
  expect(typed).toBe("하");
  was = "";
  fire("compositionstart", { data: "" });
  for (const now of ["나", "날"]) letter(now);
  composed("날");
  // What follows the end in some browsers types nothing again.
  fire("input", { data: "날", isComposing: false });
  expect(typed).toBe("하날");
  expect(field.moves).toBe(moves);
});

test("a typed syllable that Android takes up again changes at once", () => {
  insert("한");
  compose("하", "한");
  expect(shown()).toBe("하");
  compose("ㅎ", "");
  field.value = " ㅎ";
  fire("input", { data: "ㅎ", isComposing: true });
  expect(shown()).toBe("ㅎ");
  composed("ㅎ");
  expect(shown()).toBe("ㅎ");
});

test("other input methods and letters leave nothing behind", () => {
  fire("compositionstart", { data: "" });
  compose("にほん");
  compose("日本");
  expect(typed).toBe("");
  field.value = " 日本";
  composed("日本");
  insert("x");
  expect(typed).toBe("日本x");
  expect(field.value).toBe(" ");
  expect(keydown("Backspace", { keyCode: 8 })).toBeFalse();
  expect(typed).toBe("日本x\x7f");
});

test("a held Control goes with a Korean letter and with Backspace", () => {
  const control = buttons[2];
  control?.dispatchEvent(new Event("click"));
  insert("ㅊ");
  expect(typed).toBe("\x1b[12618;5u");
  insert("하");
  typed = "";
  control?.dispatchEvent(new Event("click"));
  erase();
  expect(typed).toBe("\x1b[127;5u");
  expect(field.value).toBe(" ");
});
