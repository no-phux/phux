# /// script
# dependencies = ["fonttools==4.69.1", "skia-pathops==0.9.2"]
# ///
"""uv run packaging/blood-desktop/marks.py — rebuild the bundled sidebar glyphs."""
from pathlib import Path
import re
from xml.etree import ElementTree

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

HERE = Path(__file__).resolve().parent
ASSETS = HERE.parents[1] / "clients/rune/assets/identity"


def glyph(file):
    """Convert SVG even-odd fills to the winding rule used by TrueType."""
    svg = ElementTree.parse(file).getroot()
    assert svg.get("viewBox") == "0 0 24 24", file
    pen = TTGlyphPen(None)
    for part in svg:
        path = pathops.Path()
        parse_path(part.attrib["d"], TransformPen(path.getPen(), (40, 0, 0, -40, 0, 800)))
        if part.get("fill-rule", svg.get("fill-rule")) == "evenodd":
            path.fillType = pathops.FillType.EVEN_ODD
        pathops.simplify(path, clockwise=True).draw(Cu2QuPen(pen, 0.5))
    return pen.glyph()


files = sorted(ASSETS.glob("*.svg"))
table = (HERE.parents[1] / "blood/desktop/list/program.blood").read_text()
assert re.findall(r'\("([a-z]+)", 0x', table) == [f.stem for f in files], "Update PROGRAMS in glyph order"
font = FontBuilder(960, isTTF=True)
font.font.recalcTimestamp = False
font.font["head"].created = font.font["head"].modified = 3849984000
font.setupGlyphOrder([".notdef"] + [f.stem for f in files])
font.setupCharacterMap({0xE000 + i: f.stem for i, f in enumerate(files)})
glyphs = {".notdef": TTGlyphPen(None).glyph()}
glyphs.update({f.stem: glyph(f) for f in files})
font.setupGlyf(glyphs)
font.setupHorizontalMetrics({k: (960, getattr(g, "xMin", 0)) for k, g in glyphs.items()})
font.setupHorizontalHeader(ascent=800, descent=-160)
font.setupNameTable({"familyName": "Phux Marks", "styleName": "Regular",
                     "fullName": "Phux Marks Regular", "psName": "PhuxMarks-Regular"})
font.setupOS2(sTypoAscender=800, sTypoDescender=-160, usWinAscent=800, usWinDescent=160)
font.setupPost()
font.save(HERE / "PhuxMarks.ttf")
