"""Makes the sample batch for scripts\\batch-compare-e2e.ps1: a scanned (picture-only) PDF of four
pages, rendered here, and the same pages as PNG files.

    python scripts\\make-batch-sample.py <output folder>

Page 1: a heading and three lines. Page 2: blank. Page 3: lines with one of them blurred and faint, so
engines are likely to disagree. Page 4: a tiny page, a likely failure for an OCR engine.
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageFont

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
font = ImageFont.truetype(r"C:\Windows\Fonts\arial.ttf", 44)
big = ImageFont.truetype(r"C:\Windows\Fonts\arialbd.ttf", 64)
W, H = 1700, 2200


def page_with(lines, heading=None, blur_line=None):
    img = Image.new("L", (W, H), 255)
    d = ImageDraw.Draw(img)
    y = 200
    if heading:
        d.text((150, y), heading, font=big, fill=0)
        y += 150
    for i, line in enumerate(lines):
        if i == blur_line:
            tmp = Image.new("L", (W - 300, 80), 255)
            ImageDraw.Draw(tmp).text((0, 10), line, font=font, fill=150)
            tmp = tmp.filter(ImageFilter.GaussianBlur(2.2))
            img.paste(tmp, (150, y))
        else:
            d.text((150, y), line, font=font, fill=0)
        y += 90
    return img


pages = [
    page_with(["It was a dark and stormy night,", "the rain fell in torrents on the roof,", "and the lamps along the road went out."], heading="Chapter One"),
    Image.new("L", (W, H), 255),
    page_with(["The lighthouse keeper climbed the stairs,", "counted every one of the hundred steps,", "and trimmed the wick before dawn."], heading="Chapter Two", blur_line=1),
    Image.new("L", (12, 12), 255),
]
for i, p in enumerate(pages, 1):
    p.save(os.path.join(out, f"page{i}.png"))
pages[0].convert("RGB").save(os.path.join(out, "batch.pdf"), save_all=True, append_images=[p.convert("RGB") for p in pages[1:]], resolution=200)
print(os.path.join(out, "batch.pdf"))
