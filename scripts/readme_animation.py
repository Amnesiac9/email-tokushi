#!/usr/bin/env python3
"""Build the README's theme animation: window screenshots in each theme, then
Settings pages shown over the dimmed app, cross-fading slowly (animated WebP).

  python3 scripts/readme_animation.py -o docs/screenshots/themes.webp \\
      --themes washi-dark.png washi-light.png eucalyptus.png ... \\
      --settings appearance.png reading.png ...

Theme shots: the window with a transparent background (as GNOME's window
screenshot saves it), all the same size.  Settings shots: crops of the
Settings dialog; it's placed over the first theme shot, dimmed.  Take them
in `npm run demo`.  Needs Pillow with WebP support.
"""

import argparse
import os

from PIL import Image, ImageDraw, ImageFilter

HOLD_MS, FADE_MS, FADE_STEPS = 2200, 700, 7
TITLE_BAR = 64      # px at the screenshots' scale, below the window's top edge
DIALOG_GAP = 46     # between the title bar and the dialog


def window_box(img: Image.Image) -> tuple[int, int, int, int]:
    """The opaque window inside a screenshot with a transparent shadow."""
    return img.getchannel("A").point(lambda v: 255 if v > 250 else 0).getbbox()


def dialog_crop(img: Image.Image) -> Image.Image:
    """The dialog without the dark backdrop around it (scanned along the middle)."""
    rgb = img.convert("RGB")
    bright = lambda p: sum(p) > 60
    row = [bright(rgb.getpixel((x, img.height // 2))) for x in range(img.width)]
    col = [bright(rgb.getpixel((img.width // 2, y))) for y in range(img.height)]
    left, right = row.index(True), len(row) - row[::-1].index(True)
    return img.crop((left, col.index(True), right, img.height))


def settings_frame(dialog: Image.Image, base: Image.Image) -> Image.Image:
    win = window_box(base)
    inside = base.getchannel("A").point(lambda v: 255 if v > 250 else 0)
    dimmed = Image.alpha_composite(base, Image.new("RGBA", base.size, (0, 0, 0, 140)))
    frame = Image.composite(dimmed, base, inside)

    top = win[1] + TITLE_BAR + DIALOG_GAP
    height = win[3] - top
    dialog = dialog.resize((round(dialog.width * height / dialog.height), height), Image.LANCZOS)
    radius = 12
    mask = Image.new("L", dialog.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, dialog.width - 1, dialog.height + radius), radius=radius, fill=255)
    dialog.putalpha(mask)
    left = (win[0] + win[2] - dialog.width) // 2

    shadow = Image.new("RGBA", base.size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((left, top + 6, left + dialog.width, win[3]), radius=radius, fill=(0, 0, 0, 150))
    shadow = shadow.filter(ImageFilter.GaussianBlur(14))
    shadow.putalpha(Image.composite(shadow.getchannel("A"), Image.new("L", base.size, 0), inside))
    frame = Image.alpha_composite(frame, shadow)
    frame.alpha_composite(dialog, (left, top))
    return frame


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-o", "--output", required=True)
    ap.add_argument("--themes", nargs="+", required=True)
    ap.add_argument("--settings", nargs="*", default=[])
    ap.add_argument("--width", type=int, default=1200)
    ap.add_argument("--quality", type=int, default=82)
    args = ap.parse_args()

    themes = [Image.open(p).convert("RGBA") for p in args.themes]
    base = themes[0]
    slides = themes + [settings_frame(dialog_crop(Image.open(p).convert("RGBA")), base) for p in args.settings]
    height = round(base.height * args.width / base.width)
    slides = [s.resize((args.width, height), Image.LANCZOS) for s in slides]

    frames, durations = [], []
    for i, slide in enumerate(slides):
        following = slides[(i + 1) % len(slides)]
        frames.append(slide)
        durations.append(HOLD_MS)
        for k in range(1, FADE_STEPS + 1):
            frames.append(Image.blend(slide, following, k / (FADE_STEPS + 1)))
            durations.append(FADE_MS // FADE_STEPS)
    # Every frame a key frame.  Otherwise libwebp stores each frame as the
    # change from the previous one, skipping pixels that moved by only a few
    # levels: a fade between two dark themes is all such small steps, so the
    # skips add up and the picture never leaves the first theme.
    frames[0].save(args.output, save_all=True, append_images=frames[1:], duration=durations, loop=0,
                   quality=args.quality, method=6, kmin=0, kmax=1)
    print(f"{args.output}: {len(slides)} slides, {args.width}x{height}, {os.path.getsize(args.output) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
