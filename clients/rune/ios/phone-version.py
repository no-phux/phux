"""Classify an installed phone against independent marketing/build versions."""
import re
import sys


def numeric(value: str) -> tuple:
    if not re.fullmatch(r"[0-9]+(?:\.[0-9]+)*", value):
        raise ValueError("not a dotted numeric version")
    parts = [int(part) for part in value.split(".")]
    while parts and parts[-1] == 0:
        parts.pop()
    return tuple(parts)


def state(version: str, build: str, installed_version: str, installed_build: str) -> str:
    try:
        wanted = (numeric(version), numeric(build))
        installed = (numeric(installed_version), numeric(installed_build))
    except ValueError:
        return "unknown"
    if installed[0] > wanted[0] or installed[1] > wanted[1]:
        return "newer"
    if installed == wanted:
        return "current"
    return "older"


if __name__ == "__main__":
    print(state(*sys.argv[1:]))
