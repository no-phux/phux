# The steps of a script

`desk run` drives the app with these. [How to run one](../README.md#check-and-look).

A script has one step a line. `#` starts a comment.

| Step | |
| --- | --- |
| `focus`, `blur` | The window gets or loses the focus. Begin with `focus`. |
| `type TEXT`, `key CHORD...` | `key ctrl-shift-d enter` |
| `compose TEXT` | What an input method has put together so far, in the pane with the keyboard. `compose` alone ends it. |
| `click X Y`, `right`, `middle`, `back`, `forward` | Or a name instead of a place: `click New Pane`. It waits for the name as `wait` does. |
| `move X Y`, `drag X1 Y1 X2 Y2`, `scroll X Y DY` | In points. |
| `click cell ROW COLUMN` | Any place `X Y` in these steps may be a place in the pane that has the keyboard, counted from 1: `drag cell 3 5 cell 4 10`. Fonts differ, so use this inside a pane. |
| `hold X1 Y1 X2 Y2`, `drop X Y` | A drag that stops with the button down, and its end. |
| `shift STEP`, `alt STEP`, `ctrl STEP` | With that key down: `shift click 10 20`. |
| `held key CHORD` | The key again, as a key that stays down gives it. Comes after `key CHORD`. |
| `up CHORD` | The key comes up. `key` alone leaves it down, for a program that asks. |
| `files X Y PATH, PATH` | Drops files there, as another app would. |
| `size W H` | |
| `letters PERCENT` | In a hand: the person has set the device's text to that much of its usual size. |
| `phone TOP FOOT [1]` | It is held in a hand: the bars take that much, or with `1` the keyboard at the foot. |
| `spread X Y PERCENT`, `spread off` | Two fingers with their middle there, that many hundredths as far apart as at first. `100` puts them down, and `off` lifts them. |
| `rest X Y`, `swipe X Y DY [DX]` | A finger that rests there, and one that pulls what is there by so many points. |
| `motion` | From here on things move as they do for a person. Without it each picture shows the end. |
| `run COMMAND` | `run show-beside session=other` |
| `open ITEM` | The system opens the app with a folder, a file or a `phux://` link. |
| `sh COMMAND` | A shell command beside the app, such as `sh phux new -s other --json`. `wait ended 0` waits for it. A server that it starts at `$HOME/NAME/s` ends with the run. |
| `wait TEXT`, `gone TEXT` | In the names of the tree, the text of the panes, and what was copied or opened. 5 s at most. Not for what the line typed before it shows already: `type echo a$((1+1))` and `wait a2`. |
| `mac STEP`, `linux STEP` | Any step, on that system alone: `linux key ctrl-shift-k`, `mac key cmd-k`. A script presses the keys that a person on each system has. |
| `# only linux: WHY` | The script is left out on another system, in CI too. |
| `# needs COMMAND` | An older phux has no such command, so the script is left out with a word. |
| `# before SHELL COMMAND` | Runs before the app starts, such as to write a file that it reads then. |
| `# ssh agent` | The app runs with an ssh-agent that has one key, whose public half is `~/id.pub`. |
| `# keeps windows` | The app has a file of windows, `$DESK_STATE`. `sh` can start a second one on it as `$DESK`. |
| `repeat N`, `end` | The steps between them N times. `{n}` in them is the count. |
| `sleep MS` | Only when there is nothing to wait for. |
| `still MS` | The app gets no turn for so long, and the next step ends its wait, as a person's key does after a pause. Between the steps of a `sleep` it takes turns of its own. |
| `shot FILE` | A picture. Look at it. Only relative paths: CI runs each script in a folder and keeps what is written there. |
| `tree FILE`, `screen FILE` | The accessibility tree, or the text of the panes. `-` prints it. |
