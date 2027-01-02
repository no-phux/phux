// The mouse, and a finger in its place: a tap is a click, a long one the right button, and a finger that moves turns the
// wheel, which goes on for a moment when it is let go.
import { mouseOf } from "./keys.ts";

export type Pointer = {
  /** The cell at a point of the window. */
  cellAt: (x: number, y: number) => { col: number; row: number };
  /** How high a cell is, in the window's own pixels. */
  height: () => number;
  type: (bytes: string) => void;
  /** Whether every move is wanted. */
  motion: () => boolean;
  /** A finger tapped: the keyboard is wanted. */
  tapped: () => void;
};

const LONG_MS = 500;
const SLOP = 8;
const NONE = 3;

/** What it gives back ends a glide: whoever types wants to see what they type. */
export function listen(to: HTMLElement, p: Pointer): () => void {
  const report = (kind: "down" | "up" | "move", button: number, e: PointerEvent | WheelEvent) =>
    p.type(mouseOf(kind, button, p.cellAt(e.clientX, e.clientY), e));
  let held = NONE;
  let last = "";
  const android = /Android/.test(navigator.userAgent);
  to.addEventListener("pointerdown", (e) => {
    if (e.pointerType === "touch") {
      // A long press takes the focus from the field there, and with it the keyboard from the menu that it opens.
      if (android) e.preventDefault();
      return;
    }
    to.setPointerCapture(e.pointerId);
    held = Math.min(e.button, 2);
    report("down", held, e);
  });
  to.addEventListener("pointerup", (e) => {
    if (e.pointerType === "touch" || held === NONE) return;
    report("up", held, e);
    held = NONE;
  });
  to.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" || (held === NONE && !p.motion())) return;
    const at = p.cellAt(e.clientX, e.clientY);
    const cell = `${at.col} ${at.row} ${held}`;
    if (cell === last) return;
    last = cell;
    report("move", held, e);
  });
  to.addEventListener("contextmenu", (e) => e.preventDefault());
  // After a tap the browser says it all again as a mouse, which would take the keyboard away.
  to.addEventListener("mousedown", (e) => e.preventDefault());
  // Only here does a phone open its keyboard.
  to.addEventListener("click", p.tapped);
  const wheel = wheelOf(p);
  to.addEventListener(
    "wheel",
    (e) => {
      if (e.ctrlKey) return;
      e.preventDefault();
      const unit = e.deltaMode === 1 ? p.height() : e.deltaMode === 2 ? p.height() * 10 : 1;
      wheel(e.deltaY * unit, e);
    },
    { passive: false },
  );
  return finger(to, p);
}

/** Turns a way in pixels into steps of the wheel, and keeps what is left over. */
function wheelOf(p: Pointer): (way: number, e: PointerEvent | WheelEvent) => void {
  let left = 0;
  return (way, e) => {
    left += way;
    // The client scrolls three lines for a step.
    const step = p.height() * 3;
    const at = p.cellAt(e.clientX, e.clientY);
    for (; Math.abs(left) >= step; left -= Math.sign(left) * step)
      p.type(mouseOf("down", left < 0 ? 64 : 65, at, e));
  };
}

function finger(to: HTMLElement, p: Pointer): () => void {
  let down: { id: number; x: number; y: number; moved: boolean; timer: number } | undefined;
  let last = { y: 0, at: 0, speed: 0 };
  let glide = 0;
  const rest = () => cancelAnimationFrame(glide);
  const wheel = wheelOf(p);
  const click = (button: number, e: PointerEvent) => {
    const at = p.cellAt(e.clientX, e.clientY);
    p.type(mouseOf("down", button, at, e) + mouseOf("up", button, at, e));
  };
  to.addEventListener("pointerdown", (e) => {
    rest();
    if (e.pointerType !== "touch" || down !== undefined) return;
    const timer = window.setTimeout(() => {
      down = undefined;
      click(2, e);
    }, LONG_MS);
    down = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false, timer };
    last = { y: e.clientY, at: e.timeStamp, speed: 0 };
  });
  to.addEventListener("pointermove", (e) => {
    if (down?.id !== e.pointerId) return;
    if (!down.moved && Math.hypot(e.clientX - down.x, e.clientY - down.y) < SLOP) return;
    down.moved = true;
    clearTimeout(down.timer);
    const way = last.y - e.clientY;
    const took = Math.max(e.timeStamp - last.at, 1);
    last = { y: e.clientY, at: e.timeStamp, speed: 0.6 * last.speed + 0.4 * (way / took) };
    wheel(way, e);
  });
  const up = (e: PointerEvent) => {
    if (down?.id !== e.pointerId) return;
    clearTimeout(down.timer);
    const { moved } = down;
    down = undefined;
    if (e.type === "pointercancel") return;
    if (!moved) click(0, e);
    else if (e.timeStamp - last.at < 50 && !matchMedia("(prefers-reduced-motion: reduce)").matches)
      slide(e);
  };
  const slide = (e: PointerEvent) => {
    let before = performance.now();
    const on = (now: number) => {
      const took = now - before;
      before = now;
      last.speed *= Math.exp(-took / 325);
      wheel(last.speed * took, e);
      if (Math.abs(last.speed) > 0.05) glide = requestAnimationFrame(on);
    };
    glide = requestAnimationFrame(on);
  };
  to.addEventListener("pointerup", up);
  to.addEventListener("pointercancel", up);
  return rest;
}
