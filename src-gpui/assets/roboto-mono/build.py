"""Rebuild native faces from an extracted Fontsource archive."""

import argparse
from pathlib import Path

from fontTools.merge import Merger
from fontTools.ttLib import TTFont


output = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("package", type=Path, help="Extracted Fontsource Roboto Mono package directory")
package = parser.parse_args().package
license_text = (package / "LICENSE").read_text()
subsets = ("latin", "latin-ext", "cyrillic", "cyrillic-ext", "greek", "vietnamese")
family = "GitWave Roboto Mono"

for weight, style in ((400, "Regular"), (500, "Medium")):
    inputs = [package / "files" / f"roboto-mono-{s}-{weight}-normal.woff" for s in subsets]
    font = Merger().merge([str(path) for path in inputs])
    with TTFont(inputs[0]) as source:
        font["head"].created = source["head"].created
        font["head"].modified = source["head"].modified
    font.recalcTimestamp = False
    font.flavor = None
    # A private family avoids selecting a different system-installed Roboto Mono.
    # IDs 16/17 group non-RIBBI weights on DirectWrite, CoreText and Fontconfig.
    names = {
        1: family if weight == 400 else f"{family} {style}",
        2: "Regular",
        3: f"GitWave-RobotoMono-{font['head'].fontRevision:.3f}-{style}",
        4: f"{family} {style}",
        6: f"GitWaveRobotoMono-{style}",
        13: license_text,
        16: family,
        17: style,
    }
    for name_id, value in names.items():
        font["name"].removeNames(nameID=name_id)
        font["name"].setName(value, name_id, 3, 1, 0x409)
    font.save(output / f"RobotoMono-{style}.ttf")
