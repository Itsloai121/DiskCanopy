"""Draws the icon for all three systems: a tree crown made of treemap blocks. Needs Pillow."""
from pathlib import Path

from PIL import Image, ImageDraw

S = 1024
GREENS = {"deep": "#1c7a55", "mid": "#2f9e70", "leaf": "#4cc492", "light": "#8fe3bd", "sun": "#f4c24a"}


def draw() -> Image.Image:
    # The crown: blocks of different sizes, clipped to a soft dome.
    blocks = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(blocks)
    gap = 22
    for x0, y0, x1, y1, c in [
        (90, 80, 520, 420, "mid"), (520, 80, 934, 300, "leaf"),
        (520, 300, 740, 480, "sun"), (740, 300, 934, 560, "deep"),
        (90, 420, 330, 660, "leaf"), (330, 420, 520, 660, "deep"),
        (520, 480, 740, 660, "light"), (740, 560, 934, 660, "mid"),
    ]:
        d.rectangle((x0 + gap / 2, y0 + gap / 2, x1 - gap / 2, y1 - gap / 2), fill=GREENS[c])
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle((100, 90, 924, 650), radius=230, fill=255)
    out = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    out.paste(blocks, (0, 0), Image.composite(blocks.getchannel("A"), Image.new("L", (S, S), 0), mask))
    # The trunk and the ground line.
    d = ImageDraw.Draw(out)
    d.rounded_rectangle((452, 640, 572, 900), radius=26, fill="#b07a4a")
    d.rounded_rectangle((270, 866, 754, 946), radius=40, fill=GREENS["deep"])
    return out


if __name__ == "__main__":
    img = draw()
    res = Path(__file__).resolve().parent.parent / "res"
    small = img.resize((256, 256), Image.LANCZOS)
    small.save(res / "app.ico", sizes=[(n, n) for n in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
    small.save(res / "app.png", optimize=True)
    # macOS icons keep some space around the picture.
    mac = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    inner = img.resize((S * 7 // 8, S * 7 // 8), Image.LANCZOS)
    mac.paste(inner, (S // 16, S // 16), inner)
    mac.save(res / "app.icns")
    print("app.ico, app.png and app.icns are in", res)
