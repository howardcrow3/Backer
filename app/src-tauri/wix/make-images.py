"""Draws the Windows installer's Backer artwork (WiX banner and welcome/finish image) from app/icon-source.png.

Run from the repository root: python3 app/src-tauri/wix/make-images.py  (needs Pillow and the Inter font).
WiX draws its own text on top: the dialog image's right side and the banner's left side stay plain and light.
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
ICON = Image.open(HERE.parent.parent / "icon-source.png").convert("RGBA")
INK, PAPER, SURFACE, ACCENT, MUTED, LINE = "#1c1c1c", "#f7f3ea", "#fffdf8", "#d4a853", "#a39b8e", "#d2c9b6"


def font(weight, size):
    for p in (f"/usr/share/fonts/opentype/inter/Inter-{weight}.otf", f"Inter-{weight}.otf"):
        try:
            return ImageFont.truetype(p, size)
        except OSError:
            pass
    return ImageFont.load_default()


def icon(size):
    return ICON.resize((size, size), Image.LANCZOS)


def dialog():
    """493 x 312, shown on the Welcome and Finish pages. WiX puts the title and text from x = 180 px."""
    im = Image.new("RGB", (493, 312), SURFACE)
    d = ImageDraw.Draw(im)
    d.rectangle([0, 0, 163, 311], fill=INK)
    d.rectangle([164, 0, 165, 311], fill=ACCENT)
    im.paste(icon(96), (34, 70), icon(96))
    name = "Backer"
    f = font("SemiBold", 26)
    w = d.textlength(name, font=f)
    d.text(((164 - w) / 2, 184), name, font=f, fill=PAPER)
    f2 = font("Regular", 11)
    for i, line in enumerate(["Backs up your files", "to your NAS"]):
        w = d.textlength(line, font=f2)
        d.text(((164 - w) / 2, 222 + i * 16), line, font=f2, fill=MUTED)
    f3 = font("Medium", 10)
    by = "turtlebox.studio"
    w = d.textlength(by, font=f3)
    d.text(((164 - w) / 2, 284), by, font=f3, fill=ACCENT)
    im.save(HERE / "dialog.bmp")


def banner():
    """493 x 58, across the top of the other pages. WiX puts the page title and description on the left."""
    im = Image.new("RGB", (493, 58), SURFACE)
    d = ImageDraw.Draw(im)
    im.paste(icon(40), (493 - 40 - 12, 9), icon(40))
    d.rectangle([0, 56, 492, 57], fill=ACCENT)
    im.save(HERE / "banner.bmp")


if __name__ == "__main__":
    dialog()
    banner()
