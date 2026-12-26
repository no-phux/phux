# The Interval · study 01

**How much can happen before a key bottoms out?**

Play `interval.mp4` with the lights down and the stereo channels well apart.
The first and last impacts belong to the same keystroke. Everything between
them takes place in the travel of the switch.

| Time | Direction |
| --- | --- |
| 00:00–00:04 | Stay nearly level with the grains. Let the eye hunt for a horizon. The first contact sets a red pressure wave moving. |
| 00:04–00:10 | Climb through the wave. Every point has a clock. Close enough together, the little impacts sound like weather. |
| 00:10–00:13 | Let the weather fall away. Give the eye time to recognize a print. The whole landscape belonged to one person. |
| 00:13–00:17 | An answer on the left. Another on the right, late. As the eye moves between them, the darkness behind them resolves into people. |
| 00:17–00:18 | The switch bottoms out. Cut the light before the sound dies. |

The impressions are invented. Nothing here identifies a person or measures
the size of a running phux installation. This shot tests a way to show scale.
The eventual film can discard the whole shot and keep the interval.

## The next cut to try

Reverse the point of view. Start inside the *late* answer. Find a different
landscape there, already busy when the first signal arrives. Run the same
eighteen seconds again. The audience should recognize the instant the two
shots touch by sound alone. Give the second person the choice to wait.

## Make a print

Use a C++17 compiler (`g++`), Python with NumPy, Pillow and imageio-ffmpeg,
and Bloodshot on `PATH` (tested with the Linux 0.1.1 CLI). From the repo root:

```sh
uv run --with numpy --with pillow --with imageio-ffmpeg \
  film/interval/make.py /tmp/interval --proof
uv run --with numpy --with pillow --with imageio-ffmpeg \
  film/interval/make.py /tmp/interval
```

Use a dedicated output directory. The proof writes `frames.jpg`. The full
run also writes 432 numbered PNGs, `contact.wav` and a 1920×804, 24 fps
H.264/AAC viewing copy, then runs Bloodshot QA on the picture and sound
sources. The stills are the handoff for further compositing. Keep the renders
outside the source tree.
