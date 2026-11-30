"""Maintained Machines sheet renderer cases."""
from itertools import product


def machine_colour_inventory(themes=("dark", "light")):
    desktop = (("desktop", 1100, 720, 1), ("desktop-min", 640, 360, 1))
    phone = (("phone", 393, 852, 1), ("small", 320, 568, 1),
             ("phone", 393, 852, 2), ("small", 320, 568, 2))
    cases = {}
    for form, width, height, scale in (*desktop, *phone):
        states = ("ordinary",) if form.startswith("desktop") else (
            "ordinary", "large", "keyboard", "large-keyboard")
        for state, theme, focus in product(states, themes, ("", "-focused")):
            name = f"settings/machine-colour-{form}-{state}-{theme}-{scale}x{focus}.png"
            cases[name] = (width, height, scale)
    return cases


def machine_retry_inventory(themes=("dark", "light")):
    cases = {}
    for (width, height, native), theme, large, remote in product(
        ((320, 568, "false"), (393, 852, "false"),
         (320, 340, "true"), (393, 480, "true")),
        themes, ("false", "true"), ("false", "true"),
    ):
        phases = ("", "-focused", "-confirm", "-keep", "-remove") if remote == "true" else ("", "-focused")
        for phase in phases:
            stem = (f"machine-retry-{width}x{height}-native-{native}-{theme}"
                    f"-large-{large}-remote-{remote}-2x{phase}")
            cases[f"settings/{stem}.png"] = (width, height, 2)
    return cases
