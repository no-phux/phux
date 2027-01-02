// The keyboard, through a text field that nobody sees: so input methods, dead keys and a phone's keyboard work as
// anywhere else. The field holds one character, for a phone's backspace has nothing to say in an empty one, and after
// it the Hangul that was typed last: the Korean keyboard of an iPhone has no composition, it reads the field and
// writes a syllable anew for each letter, and one of Android loses its composition when the field changes under it.
import { bytesOf, pasteOf, type Press } from "./keys.ts";

const KEPT = " ";
/** The Hangul at the end of a text. */
const HANGUL = /[\u1100-\u11ff\u3131-\u318e\uac00-\ud7a3]*$/;
/** More of it than this is cut to its end, where syllables still change. */
const MOST = 64;
/** The letters of a Korean keyboard, and what their keys write on a US one. */
const KOREAN = "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡㅃㅉㄸㄲㅆㅒㅖ";
const LATIN = "qwertyuiopasdfghjklzxcvbnmQWERTOP";
const ROW: [label: string, key: string, name: string][] = [
  ["esc", "Escape", "Escape"],
  ["tab", "Tab", "Tab"],
  ["ctrl", "Control", "Control, for the next key"],
  ["alt", "Alt", "Alt, for the next key"],
  ["←", "ArrowLeft", "Left"],
  ["↓", "ArrowDown", "Down"],
  ["↑", "ArrowUp", "Up"],
  ["→", "ArrowRight", "Right"],
  ["⋯", "Commands", "All commands"],
];

export function typing(
  field: HTMLTextAreaElement,
  row: HTMLElement,
  type: (bytes: string) => void,
): void {
  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  const android = /Android/.test(navigator.userAgent);
  const held = new Map<string, HTMLButtonElement>();
  const isHeld = (key: string) => held.get(key)?.getAttribute("aria-pressed") === "true";
  const letGo = () => held.forEach((button) => button.setAttribute("aria-pressed", "false"));
  /** What stands before it: `KEPT`, or nothing until the next `settle` after a Backspace took that. */
  let kept = KEPT;
  /** What the field holds after `kept`, all of which was typed. */
  let sent = "";
  /** How much of it is not to be changed any more, and goes with the next `settle`. */
  let done = 0;
  let composing = false;
  /** Whether a key ended the composition, so that its own end has nothing to type any more. */
  let ended = false;
  /** Leaves only what an input method may still change. The field stays as it is when that is all that it holds. */
  const settle = () => {
    sent = HANGUL.exec(sent.slice(done))?.[0] ?? "";
    done = 0;
    kept = KEPT;
    if (sent.length > MOST) sent = sent.slice(-8);
    const value = KEPT + sent;
    if (field.value === value) return;
    field.value = value;
    field.setSelectionRange(value.length, value.length);
  };
  let later: ReturnType<typeof setTimeout> | undefined;
  /**
   * Settles, but on Android not before the event is over: its keyboard would not hear that the cursor went back, and
   * would take the next word that it composes apart after one letter. Until then `sent` has all that the field holds.
   */
  const soon = () => {
    clearTimeout(later);
    if (android) later = setTimeout(settle);
    else settle();
  };
  /** The cursor may be elsewhere now: what was typed is not to be changed any more. */
  const forget = () => {
    if (composing || sent === "") return;
    done = sent.length;
    soon();
  };
  /** Whether a Backspace is for the field, which then says what became of the syllable. */
  const inField = () => sent !== "" && !isHeld("Control") && !isHeld("Alt");
  /** Whether a Backspace takes `KEPT`. Android's keyboard counts on it, and is told of the new one by `soon`. */
  const takesKept = () => android && sent === "" && kept !== "";
  /** Types a key, with what the row holds for it. False: it is the browser's. */
  const press = (e: Press) => {
    const bytes = bytesOf(
      { ...e, ctrlKey: e.ctrlKey || isHeld("Control"), altKey: e.altKey || isHeld("Alt") },
      mac && !isHeld("Alt"),
    );
    if (bytes === undefined) return false;
    type(bytes);
    letGo();
    forget();
    return true;
  };
  const text = (s: string) => {
    if (s === "") return;
    const [only, more] = Array.from(s);
    const alone = only !== undefined && more === undefined;
    // A chord is named by its key: Ctrl+ㅊ is Ctrl+C, as it is when the keyboard writes English.
    const key = alone ? (LATIN[KOREAN.indexOf(only)] ?? only) : "";
    const code = /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : "";
    if (!alone || !press({ ...PLAIN, key, code })) type(s.replaceAll("\n", "\r"));
  };
  /** Types what changed in the field. DATA is what the event has, for a field that held nothing. */
  const changed = (data: string) => {
    const now = sent === "" ? data : field.value.slice(kept.length);
    const [erased, added] = change(sent, now);
    sent = now;
    if (!composing) soon();
    if (erased > 0) type("\x7f".repeat(erased));
    text(added);
  };
  /** Types what is composed, so that a key comes after it. The `settle` of `press` or `forget` takes it from the field. */
  const finish = () => {
    [composing, ended] = [false, true];
    changed(field.value.slice(kept.length));
  };
  field.addEventListener("keydown", (e) => {
    // Android's keyboard leaves an arrow to the page while it composes. Others say 229 for what they take.
    const through = android && e.isComposing && e.key !== "Backspace";
    if ((e.isComposing && !through) || e.keyCode === 229 || e.key === "Dead") return;
    const { key, code, shiftKey, altKey, ctrlKey, metaKey } = e;
    const plain = !(shiftKey || altKey || ctrlKey || metaKey);
    if (key === "Backspace" && plain && (inField() || takesKept())) return;
    // Android's keyboard loses its place when the field does not get it. `beforeinput` types it.
    if (key === "Enter" && plain && android && !through) return;
    const altGraph = e.getModifierState("AltGraph");
    const pressed = { key, code, shiftKey, altKey, ctrlKey, metaKey, altGraph };
    if (through) {
      if (bytesOf(pressed, false) === undefined) return;
      finish();
    }
    if (press(pressed)) e.preventDefault();
  });
  field.addEventListener("beforeinput", (e) => {
    if (e.isComposing) return;
    if (e.inputType === "deleteContentBackward") {
      if (inField()) return;
      press({ ...PLAIN, key: "Backspace" });
      if (takesKept()) {
        kept = "";
        return;
      }
    } else if (e.inputType === "insertLineBreak") {
      press({ ...PLAIN, key: "Enter" });
      if (android) return;
    } else if (e.inputType === "insertText" && hasLines(e.data ?? "")) {
      type(pasteOf(e.data ?? ""));
      forget();
    } else return;
    e.preventDefault();
  });
  field.addEventListener("input", (e) => {
    const { inputType, isComposing } = e as InputEvent;
    if (android && inputType === "insertLineBreak" && !isComposing) {
      // `beforeinput` typed it. It goes from the field with the next `settle`, and a Backspace before that is for it.
      sent = field.value.slice(kept.length);
      done = sent.length;
      soon();
      return;
    }
    // What is composed waits for its end, but a syllable that was typed and is taken up again changes at once.
    const going = composing || isComposing;
    // Under a held Control or Alt a letter is their key, and does not wait for the end of what is composed.
    if (going && android && (isHeld("Control") || isHeld("Alt"))) return finish();
    if (going && (sent === "" || field.value.startsWith(kept + sent))) return;
    changed((e as InputEvent).data ?? "");
  });
  field.addEventListener("compositionstart", () => {
    [composing, ended] = [true, false];
    // What is composed stays in the field until it is done.
    clearTimeout(later);
  });
  field.addEventListener("compositionend", (e) => {
    composing = false;
    if (!ended) changed(e.data);
    ended = false;
  });
  field.addEventListener("paste", (e) => {
    e.preventDefault();
    const pasted = e.clipboardData?.getData("text/plain") ?? "";
    if (pasted === "") return;
    type(pasteOf(pasted));
    forget();
  });
  field.addEventListener("focus", () => type("\x1b[I"));
  field.addEventListener("blur", () => {
    type("\x1b[O");
    forget();
  });
  addEventListener("pointerdown", forget, true);
  for (const [label, key, name] of ROW) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.setAttribute("aria-label", name);
    // It leaves the keyboard where it is.
    button.addEventListener("pointerdown", (e) => e.preventDefault());
    const holds = key === "Control" || key === "Alt";
    if (holds) {
      held.set(key, button);
      button.setAttribute("aria-pressed", "false");
    }
    button.addEventListener("click", () => {
      // Android's keyboard keeps what it composes until the next letter, which is after this key.
      if (android && composing) {
        finish();
        forget();
      }
      if (holds) button.setAttribute("aria-pressed", String(!isHeld(key)));
      else if (key === "Commands") type("\x01 ");
      else press({ ...PLAIN, key });
    });
    row.append(button);
  }
  settle();
}

/** Whether a line break is inside, and not only the Enter at its end. Nobody types that in one piece: the keyboard of
 * Android writes what is tapped in its clipboard so. */
function hasLines(text: string): boolean {
  const before = text.replace(/(\r\n|\r|\n)$/, "");
  return before.trim() !== "" && /[\r\n]/.test(before);
}

/** How many characters go from the end of WAS to make it NOW, and what is typed then. */
export function change(was: string, now: string): [erased: number, added: string] {
  const [old, all] = [Array.from(was), Array.from(now)];
  let same = 0;
  while (same < old.length && old[same] === all[same]) same++;
  return [old.length - same, all.slice(same).join("")];
}

type Size = { width: number; height: number };

/** Whether a phone's keyboard is there after the page got another size. No event says it, but it takes a good part of
 * the height and none of the width. A turned phone tells nothing. */
export function isUp(was: boolean, before: Size, now: Size): boolean {
  const grown = now.height - before.height;
  return before.width !== now.width || Math.abs(grown) < 100 ? was : grown < 0;
}

/** Android shows the keyboard after any touch while the field has the focus, also one that was put away. So a touch
 * asks for none while it is away. What it gives back is for the one touch that wants it. */
export function keyboard(field: HTMLTextAreaElement): () => void {
  if (/Android/.test(navigator.userAgent)) {
    const size = () => ({ width: innerWidth, height: innerHeight });
    let [up, before] = [false, size()];
    addEventListener("resize", () => {
      const now = size();
      up = isUp(up, before, now);
      before = now;
    });
    addEventListener("pointerdown", () => void (up || (field.inputMode = "none")), true);
  }
  return () => {
    field.inputMode = "";
    field.focus({ preventScroll: true });
  };
}

const PLAIN: Press = {
  key: "",
  code: "",
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  altGraph: false,
};
