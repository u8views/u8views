#!/usr/bin/env python3
"""Draws frontend/images/og-image.png (1200x630), the picture of link previews. Needs Pillow and DejaVu Sans Bold.
Run on the host when the look changes: python3 -I scripts/og-image.py; then `just fe-sync`."""
from PIL import Image, ImageDraw, ImageFont

W, H = 1200, 630
BG, INK, MUTED = (23, 23, 31), (255, 255, 255), (170, 176, 190)
DARK, BLUE = (36, 41, 47), (61, 107, 229)
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"


def font(size):
    return ImageFont.truetype(FONT, size)


image = Image.new("RGB", (W, H), BG)
draw = ImageDraw.Draw(image)

draw.rounded_rectangle((80, 90, 80 + 360, 90 + 100), radius=18, fill=DARK)
draw.rounded_rectangle((80 + 150, 90, 80 + 360, 90 + 100), radius=18, fill=BLUE)
draw.rectangle((80 + 150, 90, 80 + 190, 90 + 100), fill=BLUE)
draw.text((80 + 75, 140), "u8", font=font(52), fill=INK, anchor="mm")
draw.text((80 + 255, 140), "views", font=font(48), fill=INK, anchor="mm")

draw.text((80, 280), "Profile views counter", font=font(68), fill=INK)
draw.text((80, 375), "for your GitHub README", font=font(68), fill=INK)
draw.text((80, 520), "Free and open source · public data only", font=font(36), fill=MUTED)


image.save("frontend/images/og-image.png", optimize=True)
