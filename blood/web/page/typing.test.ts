import { afterEach, beforeEach, describe, expect, test } from "bun:test";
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

const start = () => {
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
};
beforeEach(start);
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

test("a held Control or Alt goes with a Korean letter as with the English one of its key", () => {
  for (const [held, letter, said] of [
    [2, "ㅊ", "\x1b[99;5u"],
    [2, "c", "\x1b[99;5u"],
    [2, "ㅈ", "\x1b[119;5u"],
    [2, "ㅉ", "\x1b[119:87;5u"],
    [2, "W", "\x1b[119:87;5u"],
    [2, "ㅇ", "\x1b[100;5u"],
    [3, "ㅠ", "\x1b[98;3u"],
    // No key has a whole syllable.
    [2, "한", "\x1b[54620;5u"],
  ] as const) {
    start();
    buttons[held]?.dispatchEvent(new Event("click"));
    insert(letter);
    expect(typed).toBe(said);
  }
});

test("a held Control goes with a Korean letter and with Backspace", () => {
  const control = buttons[2];
  control?.dispatchEvent(new Event("click"));
  insert("ㅊ");
  expect(typed).toBe("\x1b[99;5u");
  insert("하");
  typed = "";
  control?.dispatchEvent(new Event("click"));
  erase();
  expect(typed).toBe("\x1b[127;5u");
  expect(field.value).toBe(" ");
});

describe("on Android", () => {
  const agent = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  beforeEach(() => {
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { platform: "Linux aarch64", userAgent: "Mozilla/5.0 (Linux; Android 15)" },
    });
    start();
  });
  afterEach(() => {
    if (agent !== undefined) Object.defineProperty(globalThis, "navigator", agent);
  });
  const moment = () => new Promise((then) => setTimeout(then, 5));
  /** Composes a word, a letter at a time, as the keyboard does. */
  const word = (...steps: string[]) => {
    fire("compositionstart", { data: "" });
    let was = "";
    for (const now of steps) {
      field.value = field.value.slice(0, field.value.length - was.length) + now;
      fire("input", { data: now, isComposing: true });
      was = now;
    }
    composed(was);
  };

  test("the field is put back after a letter, but not before its event is over", async () => {
    const moves = field.moves;
    insert("a");
    insert("b");
    expect([field.value, field.moves]).toEqual([" ab", moves]);
    await moment();
    expect([field.value, field.moves]).toEqual([" ", moves + 1]);
    insert("c");
    expect(typed).toBe("abc");
  });

  test("a letter and at once Hangul are each typed once", async () => {
    insert("a");
    // The keyboard writes 하 anew as 한, in compositions or without.
    insert("하");
    compose("한", "하");
    composed("한");
    expect(typed).toBe("a하\x7f한");
    await moment();
    expect(field.value).toBe(" 한");
    word("ㄱ", "그", "글");
    await moment();
    expect(typed).toBe("a하\x7f한글");
  });

  test("a composition right after a letter keeps the field until it is done", async () => {
    insert("a");
    const moves = field.moves;
    fire("compositionstart", { data: "" });
    compose("ㅎ");
    await moment();
    expect([field.value, field.moves]).toEqual([" aㅎ", moves]);
    field.value = " a한";
    composed("한");
    expect([field.value, field.moves]).toEqual([" a한", moves]);
    await moment();
    expect([field.value, typed]).toEqual([" 한", "a한"]);
  });

  test("a held Control puts nothing back inside the event, and a Backspace at once is typed once", async () => {
    buttons[2]?.dispatchEvent(new Event("click"));
    const moves = field.moves;
    insert("ㅊ");
    expect([field.value, field.moves]).toEqual([" ㅊ", moves]);
    erase();
    expect(typed).toBe("\x1b[99;5u\x7f");
    insert("ㅊ");
    insert("하");
    keydown("ArrowLeft");
    await moment();
    expect(field.value).toBe(" ");
  });

  test("a Backspace takes the kept space too, is typed once, and the space comes back later", async () => {
    const back = () => {
      if (keydown("Backspace", { keyCode: 8 })) erase();
    };
    back();
    expect([field.value, typed]).toEqual(["", "\x7f"]);
    // Before the space is back.
    back();
    insert(" ");
    insert("a");
    word("ㅎ", "하");
    expect(typed).toBe("\x7f\x7f a하");
    await moment();
    expect(field.value).toBe(" 하");
    back();
    back();
    await moment();
    expect([field.value, typed]).toEqual([" ", "\x7f\x7f a하\x7f\x7f"]);
  });

  /** A clip as Gboard gives it: all in one `beforeinput`, and an `input` for each line and each break. */
  const clip = (data: string) => {
    if (!fire("beforeinput", { inputType: "insertText", data })) return;
    field.value += data;
    for (const part of data.split(/(\n)/))
      if (part !== "")
        fire("input", { inputType: "insertText", data: part === "\n" ? null : part });
  };

  test("a clip of several lines is a paste, and what is typed around it stays typed", async () => {
    insert("a");
    clip("echo ONE\necho TWO");
    insert("b");
    expect(typed).toBe("a\x1b[200~echo ONE\necho TWO\x1b[201~b");
    await moment();
    expect(field.value).toBe(" ");
    typed = "";
    insert("하");
    clip("x\r\ny\n");
    compose("ㄴ");
    composed("ㄴ");
    expect(typed).toBe("하\x1b[200~x\r\ny\n\x1b[201~ㄴ");
  });

  test("an Enter at the end of a word is an Enter", () => {
    for (const [data, said] of [
      ["word\n", "word\r"],
      ["one line", "one line"],
    ] as const) {
      start();
      clip(data);
      expect(typed).toBe(said);
    }
  });

  test("what was composed is no paste, whatever is in it", () => {
    fire("compositionstart", { data: "" });
    fire("beforeinput", { inputType: "insertCompositionText", data: "a\nb", isComposing: true });
    field.value = " a\nb";
    fire("input", { data: "a\nb", isComposing: true });
    composed("a\nb");
    expect(typed).toBe("a\rb");
  });

  const enter = (more: object = {}) => {
    if (!keydown("Enter", { keyCode: 13, ...more })) return;
    if (!fire("beforeinput", { inputType: "insertLineBreak", data: null })) return;
    field.value += "\n";
    fire("input", { inputType: "insertLineBreak", data: null });
  };

  test("an Enter reaches the field, is typed once, and goes again after its event", async () => {
    insert("a");
    insert("b");
    const moves = field.moves;
    enter();
    expect([field.value, field.moves, typed]).toEqual([" ab\n", moves, "ab\r"]);
    await moment();
    expect([field.value, field.moves]).toEqual([" ", moves + 1]);
    word("ㅎ", "하", "한");
    word("ㄱ", "그", "글");
    expect(typed).toBe("ab\r한글");
  });

  test("what follows an Enter at once is typed once", async () => {
    word("ㅎ", "하", "한");
    for (let n = 0; n < 3; n++) enter();
    insert("x");
    word("ㄱ", "그", "글");
    expect(typed).toBe("한\r\r\rx글");
    await moment();
    expect(field.value).toBe(" 글");
    typed = "";
    enter();
    // The line break that is still in the field is not the syllable before it.
    if (keydown("Backspace", { keyCode: 8 })) erase();
    expect(typed).toBe("\r\x7f");
  });

  test("an Enter after a Backspace that took the kept space is typed once", async () => {
    if (keydown("Backspace", { keyCode: 8 })) erase();
    enter();
    insert("a");
    expect(typed).toBe("\x7f\ra");
    await moment();
    expect(field.value).toBe(" ");
  });

  test("an Enter with Shift or a held Control is a key of its own", () => {
    enter({ shiftKey: true });
    expect([typed, field.value]).toEqual(["\x1b[13;2u", " "]);
    typed = "";
    buttons[2]?.dispatchEvent(new Event("click"));
    enter();
    expect(typed).toBe("\x1b[13;5u");
  });

  test("a key that is no text ends what is composed, and comes after it", async () => {
    for (const [key, said] of [
      ["ArrowLeft", "\x1b[57350;1u"],
      ["ArrowUp", "\x1b[57352;1u"],
      ["Home", "\x1b[57356;1u"],
      ["End", "\x1b[57357;1u"],
      ["Tab", "\t"],
      ["Enter", "\r"],
    ] as const) {
      start();
      fire("compositionstart", { data: "" });
      compose("한");
      expect(keydown(key, { isComposing: true })).toBeFalse();
      // Once more, as a held key does.
      expect(keydown(key, { isComposing: true })).toBeFalse();
      expect([typed, field.value]).toEqual([`한${said}${said}`, " 한"]);
      await moment();
      expect(field.value).toBe(" ");
      // The browser may still tell of its end.
      composed("한");
      word("ㄱ", "그", "글");
      expect(typed).toBe(`한${said}${said}글`);
    }
  });

  test("a key that the input method takes, or that types nothing, leaves what is composed", async () => {
    fire("compositionstart", { data: "" });
    compose("한");
    expect(keydown("ArrowLeft", { isComposing: true, keyCode: 229 })).toBeTrue();
    expect(keydown("Shift", { isComposing: true })).toBeTrue();
    expect(keydown("Backspace", { isComposing: true, keyCode: 8 })).toBeTrue();
    await moment();
    expect([typed, field.value]).toEqual(["", " 한"]);
    composed("한");
    expect(typed).toBe("한");
  });

  test("a key of the row ends what is composed, and comes after it", async () => {
    for (const [at, said] of [
      [0, "\x1b[27;1u"],
      [1, "\t"],
      [4, "\x1b[57350;1u"],
      [7, "\x1b[57351;1u"],
      [8, "\x01 "],
    ] as const) {
      start();
      fire("compositionstart", { data: "" });
      compose("한");
      buttons[at]?.dispatchEvent(new Event("click"));
      expect([typed, field.value]).toEqual([`한${said}`, " 한"]);
      await moment();
      expect(field.value).toBe(" ");
      // The browser may still tell of its end.
      composed("한");
      word("ㄱ", "그", "글");
      expect(typed).toBe(`한${said}글`);
    }
  });

  test("a Control of the row that is held while a syllable is composed comes after it", async () => {
    fire("compositionstart", { data: "" });
    compose("한");
    buttons[2]?.dispatchEvent(new Event("click"));
    expect(typed).toBe("한");
    await moment();
    expect(field.value).toBe(" ");
    composed("한");
    keydown("ArrowLeft");
    expect(typed).toBe("한\x1b[57350;5u");
  });

  test("a letter that is composed under a held Control is its key at once, and starts anew", async () => {
    buttons[2]?.dispatchEvent(new Event("click"));
    fire("compositionstart", { data: "" });
    compose("ㅊ");
    expect([typed, field.value]).toEqual(["\x1b[99;5u", " ㅊ"]);
    expect(buttons[2]?.getAttribute("aria-pressed")).toBe("false");
    await moment();
    expect(field.value).toBe(" ");
    composed("ㅊ");
    word("ㅎ", "하", "한");
    expect(typed).toBe("\x1b[99;5u한");
  });
});
