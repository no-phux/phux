# The desktop app and its displays

What to try by hand on a Mac with an external monitor before a release of the
desktop app. The tests tell a window of made-up changes; only a person can
close a lid.

Open two windows with a pane each, and run this in both, so that a pane that
stands still is easy to see:

```sh
while date; do sleep 1; done
```

After each step both windows are there, the time goes on in both, and motion
is smooth: open and close Find with Cmd-K, and split a pane. The app must not
have started again, which adds to `crashes.txt` beside `desktop.json`.

| Step | How |
| --- | --- |
| Sleep and wake | Apple menu → Sleep, wait a minute, wake it |
| Only the displays sleep | `pmset displaysleepnow`, wait a minute, press a key |
| Lid | Close it with the monitor connected, then open it. Again without a monitor |
| Monitor off | Switch it off with a window on it, wait a minute, switch it on |
| Monitor unplugged | Pull the cable with a window on it, and put it back |
| Opened in the dark | With a window on it asleep or off, open a new one by `open -a Phux`, then wake it |
| Another scale | Drag a window between a Retina display and one that is not: letters stay sharp |
| Full screen | Put a window in full screen on the monitor, then sleep and wake, and unplug it |
| A desktop moved | Connect a monitor, and drag a desktop in Mission Control onto it |

When motion stands still and the time goes on, the display link has stopped:
look at `mac/display_mac.h` in
[the patches](../../blood/desktop/patches/README.md). When a window is blank,
note whether typing brings it back. File either with the step, the macOS
version and the monitor.
