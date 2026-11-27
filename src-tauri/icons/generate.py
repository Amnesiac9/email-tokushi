#!/usr/bin/env python3
"""Generate the app icons from the 32x32 pixel-art sprite below.

Every size is a whole-number nearest-neighbor upscale, so pixels stay crisp.
Edit SPRITE or PALETTE, then run: python3 src-tauri/icons/generate.py
Requires Pillow.
"""
from pathlib import Path

from PIL import Image

SPRITE = """
...uuuuuuuuuuuuuuuuuuuuuuuuuu...
..tttttttttttttttttttttttttttt..
.tttttttttttttttttttttttttttttt.
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
tttoooooooooooooooooooooooooottt
tttovvffffffffffffffffffffvvoktt
tttoddvvffffffffffffffffvvdsoktt
tttoppddvvffffffffffffvvddpsoktt
tttoppppddvvffffffffvvddpppsoktt
tttoppppppddvvfrrfvvddpppppsoktt
tttoppppppppddrwRrddpppppppsoktt
tttopppppppppprRRrpppppppppsoktt
tttoppppppppppprrppppppppppsoktt
tttopppppppppppppppppppppppsoktt
tttopppppppppsppppsppppppppsoktt
tttopppppppssppppppssppppppsoktt
tttopppppssppppppppppssppppsoktt
tttopppssppppppppppppppssppsoktt
tttopssppppppppppppppppppsssoktt
tttossssssssssssssssssssssssoktt
tttooooooooooooooooooooooooooktt
ttttkkkkkkkkkkkkkkkkkkkkkkkkkktt
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
tttttttttttttttttttttttttttttttt
.tttttttttttttttttttttttttttttt.
..tttttttttttttttttttttttttttt..
...kkkkkkkkkkkkkkkkkkkkkkkkkk...
"""

PALETTE = {
    ".": "#00000000",  # transparent
    "u": "#34383d",    # tile top edge
    "t": "#26292d",    # tile
    "k": "#17181a",    # tile bottom edge / drop shadow
    "o": "#3b2f24",    # envelope outline
    "p": "#ecdcbf",    # paper
    "s": "#d4bc95",    # paper shade and back folds
    "f": "#dcc6a0",    # flap
    "d": "#cdb48b",    # shadow under the flap
    "v": "#8f6a3e",    # flap edge
    "r": "#a03326",    # wax seal rim
    "R": "#c94a36",    # wax seal
    "w": "#ec8e70",    # wax seal highlight
}

OUT = Path(__file__).resolve().parent


def rgba(hex_color: str) -> tuple[int, int, int, int]:
    h = hex_color.lstrip("#")
    if len(h) == 6:
        h += "ff"
    return tuple(int(h[i : i + 2], 16) for i in (0, 2, 4, 6))


def sprite() -> Image.Image:
    rows = SPRITE.split()
    assert len(rows) == 32 and all(len(r) == 32 for r in rows), "sprite must be 32x32"
    img = Image.new("RGBA", (32, 32))
    for y, row in enumerate(rows):
        for x, ch in enumerate(row):
            img.putpixel((x, y), rgba(PALETTE[ch]))
    return img


def main() -> None:
    base = sprite()
    size = lambda n: base.resize((n, n), Image.NEAREST)

    size(32).save(OUT / "32x32.png")
    size(128).save(OUT / "128x128.png")
    size(256).save(OUT / "128x128@2x.png")
    size(512).save(OUT / "icon.png")

    # 16px can't be a whole-number scale of a 32px sprite; box-filter it.
    small = base.resize((16, 16), Image.BOX)
    ico = [small] + [size(n) for n in (32, 64, 128, 256)]
    ico[-1].save(OUT / "icon.ico", sizes=[im.size for im in ico], append_images=ico[:-1])

    icns = [size(n) for n in (32, 64, 128, 256, 512, 1024)]
    icns[-1].save(OUT / "icon.icns", append_images=icns[:-1])


if __name__ == "__main__":
    main()
