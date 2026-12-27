// The keyboard, through a text field that nobody sees: so input methods, dead keys and a phone's keyboard work as
// anywhere else. The field holds one character, for a phone's backspace has nothing to say in an empty one.
import { bytesOf, pasteOf, type Press } from "./keys.ts";

const KEPT = " ";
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
  const held = new Map<string, HTMLButtonElement>();
  const isHeld = (key: string) => held.get(key)?.getAttribute("aria-pressed") === "true";
  const letGo = () => held.forEach((button) => button.setAttribute("aria-pressed", "false"));
  const reset = () => {
    field.value = KEPT;
    field.setSelectionRange(1, 1);
  };
  /** Types a key, with what the row holds for it. False: it is the browser's. */
  const press = (e: Press) => {
    const bytes = bytesOf(
      { ...e, ctrlKey: e.ctrlKey || isHeld("Control"), altKey: e.altKey || isHeld("Alt") },
      mac && !isHeld("Alt"),
    );
    if (bytes === undefined) return false;
    type(bytes);
    letGo();
    return true;
  };
  const text = (s: string) => {
    if (s === "") return;
    const [only, more] = Array.from(s);
    const alone = only !== undefined && more === undefined;
    const code = alone && /[a-z]/i.test(only) ? `Key${only.toUpperCase()}` : "";
    if (!alone || !press({ ...PLAIN, key: only, code })) type(s.replaceAll("\n", "\r"));
  };
  field.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229 || e.key === "Dead") return;
    const { key, code, shiftKey, altKey, ctrlKey, metaKey } = e;
    if (
      press({
        key,
        code,
        shiftKey,
        altKey,
        ctrlKey,
        metaKey,
        altGraph: e.getModifierState("AltGraph"),
      })
    )
      e.preventDefault();
  });
  field.addEventListener("beforeinput", (e) => {
    if (e.isComposing) return;
    if (e.inputType === "deleteContentBackward") press({ ...PLAIN, key: "Backspace" });
    else if (e.inputType === "insertLineBreak") press({ ...PLAIN, key: "Enter" });
    else return;
    e.preventDefault();
  });
  field.addEventListener("input", (e) => {
    if ((e as InputEvent).isComposing) return;
    text((e as InputEvent).data ?? "");
    reset();
  });
  field.addEventListener("compositionend", (e) => {
    text(e.data);
    reset();
  });
  field.addEventListener("paste", (e) => {
    e.preventDefault();
    const pasted = e.clipboardData?.getData("text/plain") ?? "";
    if (pasted !== "") type(pasteOf(pasted));
  });
  field.addEventListener("focus", () => type("\x1b[I"));
  field.addEventListener("blur", () => type("\x1b[O"));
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
      if (holds) button.setAttribute("aria-pressed", String(!isHeld(key)));
      else if (key === "Commands") type("\x01 ");
      else press({ ...PLAIN, key });
    });
    row.append(button);
  }
  row.hidden = !matchMedia("(pointer: coarse)").matches;
  reset();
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
