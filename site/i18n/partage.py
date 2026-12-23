#!/usr/bin/env python3
"""Builds the English share image (site/media/photos/partage-1200x630-en.jpg).

Same composition as the French one: the start-line scene, a dark gradient on the left,
the logo, the headline and the URL. Needs Pillow and the repository fonts.
Usage (from the repository root): python site/i18n/partage.py
"""
from PIL import Image, ImageDraw, ImageFont

FOND = "site/media/photos/decor-depart-1280.webp"
LOGO = "assets/branding/png/logo/logo_horizontal_1304.png"
TITRE = "assets/branding/police/ChakraPetch-Bold.ttf"
TEXTE = "assets/fonts/Manrope.ttf"
SORTIE = "site/media/photos/partage-1200x630-en.jpg"
L, H = 1200, 630
ORANGE, BLANC, GRIS = (240, 138, 60), (245, 245, 247), (215, 217, 222)

fond = Image.open(FOND).convert("RGB")
k = max(L / fond.width, H / fond.height)
fond = fond.resize((round(fond.width * k), round(fond.height * k)), Image.LANCZOS)
x0, y0 = (fond.width - L) // 2, (fond.height - H) // 2
img = fond.crop((x0, y0, x0 + L, y0 + H))

# Dégradé sombre de gauche à droite
voile = Image.new("RGBA", (L, H))
px = voile.load()
for x in range(L):
    a = 235 if x < 380 else max(0, int(235 * (1 - (x - 380) / 520)))
    for y in range(H):
        px[x, y] = (24, 25, 28, a)
img = Image.alpha_composite(img.convert("RGBA"), voile)

logo = Image.open(LOGO).convert("RGBA")
logo = logo.resize((330, round(logo.height * 330 / logo.width)), Image.LANCZOS)
img.alpha_composite(logo, (64, 72))

d = ImageDraw.Draw(img)
ft = ImageFont.truetype(TITRE, 64)
d.text((64, 244), "Create the game", font=ft, fill=BLANC)
y = 316
d.text((64, y), "you ", font=ft, fill=BLANC)
d.text((64 + d.textlength("you ", font=ft), y), "imagine.", font=ft, fill=ORANGE)

fs = ImageFont.truetype(TEXTE, 26)
try:
    fs.set_variation_by_axes([400])
except Exception:
    pass
d.text((64, 418), "A free, open source 2D and 3D game engine.", font=fs, fill=GRIS)
d.text((64, 455), "A built-in AI takes care of the technical side.", font=fs, fill=GRIS)
d.text((64, 572), "se.simplegames.fr", font=fs, fill=ORANGE)

img.convert("RGB").save(SORTIE, quality=86, optimize=True, progressive=True)
print("écrit :", SORTIE)
