# /// script
# dependencies = ["ds-store==1.3.3", "mac-alias==2.2.3", "pillow==12.0.0"]
# ///
"""uv run packaging/blood-desktop/image.py — rebuild, on a Mac, what the window of the disk image looks like.

image.tiff is the picture with the arrow. image.DS_Store tells Finder to show it, and where the icons go.
image.sh puts both into the image, so that a release needs neither these packages nor a Finder.
"""
from datetime import datetime, timezone
from pathlib import Path
import plistlib
import subprocess
import tempfile

from ds_store import DSStore
from mac_alias import Alias, TargetInfo, VolumeInfo
from mac_alias.alias import ALIAS_FIXED_DISK, ALIAS_HFS_VOLUME_SIGNATURE, ALIAS_KIND_FILE
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
NAME = plistlib.loads((HERE / "Info.plist").read_bytes())["CFBundleName"]
WIDTH, HEIGHT, ROW = 600, 400, 180
APP, APPLICATIONS = 150, 450
PICTURE = ".background.tiff"


def picture(scale):
    # Drawn four times as large, for smooth edges.
    by = scale * 4
    image = Image.new("RGB", (WIDTH * by, HEIGHT * by), (242, 240, 232))
    draw = ImageDraw.Draw(image)
    left, right = APP + 105, APPLICATIONS - 105
    points = [(right - 22, ROW - 22), (right, ROW), (right - 22, ROW + 22)]
    for line in ([(left, ROW), (right, ROW)], points):
        draw.line([(x * by, y * by) for x, y in line], fill=(176, 30, 42), width=6 * by, joint="curve")
    for x, y in [(left, ROW), *points]:
        draw.ellipse([(x - 3) * by, (y - 3) * by, (x + 3) * by, (y + 3) * by], fill=(176, 30, 42))
    return image.resize((WIDTH * scale, HEIGHT * scale), Image.Resampling.LANCZOS)


with tempfile.TemporaryDirectory() as work:
    files = [f"{work}/1.png", f"{work}/2.png"]
    for scale, file in enumerate(files, 1):
        picture(scale).save(file, dpi=(72 * scale, 72 * scale))
    subprocess.run(["tiffutil", "-cathidpicheck", *files, "-out", HERE / "image.tiff"], check=True)

# Finder finds the picture by the names: the number and the times are those of no real volume.
when = datetime(2026, 1, 1, tzinfo=timezone.utc)
volume = VolumeInfo(NAME, when, ALIAS_HFS_VOLUME_SIGNATURE, ALIAS_FIXED_DISK, 0, b"\0\0")
target = TargetInfo(ALIAS_KIND_FILE, PICTURE, 2, 0, when, b"\0" * 4, b"\0" * 4)
target.folder_name = NAME
target.carbon_path = f"{NAME}:{PICTURE}"
target.posix_path = f"/{PICTURE}"
with DSStore.open(str(HERE / "image.DS_Store"), "w+") as store:
    store["."]["vSrn"] = ("long", 1)
    store["."]["icvl"] = ("type", b"icnv")
    store["."]["bwsp"] = {
        "WindowBounds": f"{{{{200, 200}}, {{{WIDTH}, {HEIGHT}}}}}",
        "ContainerShowSidebar": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ShowToolbar": False,
    }
    # No pBBk record beside the alias: with one, Finder of macOS 26.2 shows no picture.
    store["."]["icvp"] = {
        "viewOptionsVersion": 1,
        "backgroundType": 2,
        "backgroundImageAlias": Alias(volume=volume, target=target).to_bytes(),
        "arrangeBy": "none",
        "iconSize": 112.0,
        "textSize": 14.0,
        "labelOnBottom": True,
        "showItemInfo": False,
        "showIconPreview": False,
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
    }
    store[f"{NAME}.app"]["Iloc"] = (APP, ROW)
    store["Applications"]["Iloc"] = (APPLICATIONS, ROW)
