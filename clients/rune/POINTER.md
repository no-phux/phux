# Pointer, wheel and trackpad

How the desktop app moves through history and the layout under a mouse
wheel, a trackpad and the keyboard's paging keys.

## Scrolling history

- **Trackpad.** Two fingers move the view point by point: a part of a row
  is drawn as such, and the view keeps a part of a row where the fingers
  leave it.
- **Mouse wheel.** A notch moves three rows, eased over about a tenth of a
  second instead of landing at once. Notches that arrive while one is still
  under way add up, so a quick spin keeps going and stops where the wheel
  does.
- **Page Up / Page Down.** The paging shortcuts (and their half-page forms)
  glide a page, a little short of a screenful so a row stays in view, the
  same way.
- **Off.** Settings → **Smooth scrolling** (`[rune] smooth-scroll =
  false`) lands notches and pages as whole rows at once. Reduce Motion lands
  them whole either way.
- **Programs.** A program that reports the mouse gets the wheel itself, and
  a full-screen program gets arrow keys (Settings → **Scroll full-screen
  programs with arrows**, `[rune] wheel-arrows`); neither is eased. Typing, which returns to the
  live tail, or a trackpad's scroll ends a glide where it is.

## The history rail

Scrolled back, a thin thumb on the pane's right edge shows where the view
is in the history and how much of it shows. It moves with the view, part
rows included, and fades out when the view returns to the live tail.

- **Hover** widens it, so it is easy to grab.
- **Drag** the thumb to scrub through history. The text moves evenly with
  it, a part of a row at a time, as under two fingers; the top of the
  track shows history's first row.
- **Press beside** the thumb to move a page toward the pointer.

The rail is a pointer control only: screen readers move through history
with the paging shortcuts. On a phone the rail only shows where the view
is; it lies over the grid's last points, so a finger there scrolls
history and selects text as it does anywhere on the grid.

## Resizing

While the window is being resized or a divider dragged, panes redraw at
every frame, but the programs in them are told their new size at most ten
times a second, and the exact final size once the edge stops. A shell or
an editor redraws a few times instead of once a frame.

## Trackpad gestures

On a Mac trackpad, over the panes:

- **Spread two fingers** over a pane to zoom it; **pinch** to restore the
  split. The pane follows the fingers until the pinch counts, and settles
  back if they lift before. One pinch toggles once, however far it goes.
- **Double-tap with two fingers** (smart zoom) to zoom a pane or restore
  the split.
- **Swipe sideways** with two fingers, starting at the sidebar's edge, to
  show (rightward) or hide (leftward) the sidebar. A swipe that starts
  elsewhere scrolls as usual.

Settings → **Trackpad gestures** (`[rune] trackpad-gestures = false`) turns
these off. Ctrl and the wheel is not a pinch here, and a phone keeps its
own touch gestures.
