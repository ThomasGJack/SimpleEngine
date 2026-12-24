#!/usr/bin/env python3
"""Textures peintes de l'aérodrome (piste, aire de départ, cibles). usage : textures.py DOSSIER"""
import math
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = sys.argv[1]
rng = np.random.default_rng(7)
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"


def ground(w, h, base, scale, grain=7):
    """Bitume : grain fin et grandes taches."""
    img = rng.normal(0, grain, (h, w))
    for cell, force in ((40, 7), (160, 9)):
        small = rng.normal(0, 1, (h // cell + 2, w // cell + 2)).astype("float32")
        img += force * np.asarray(Image.fromarray(small).resize((w, h), Image.BICUBIC))
    return Image.fromarray(np.clip(np.array(base)[None, None] + img[..., None], 0, 255).astype("uint8"))


def paint(img, draw_on, wear=0.16):
    """Peinture usée par-dessus le bitume."""
    layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
    draw_on(ImageDraw.Draw(layer), layer)
    a = np.asarray(layer.split()[3]).astype(float)
    a *= np.clip(1 - wear * np.abs(rng.normal(0, 1, a.shape)), 0, 1)
    layer.putalpha(Image.fromarray(a.astype("uint8")))
    img.paste(layer, (0, 0), layer)
    return img


WHITE, YELLOW, RED, BLUE = (232, 232, 226, 255), (240, 178, 24, 255), (200, 40, 30, 255), (30, 90, 190, 255)


def text(layer, at, s, size, turn, color=WHITE):
    f = ImageFont.truetype(FONT, size)
    box = f.getbbox(s)
    t = Image.new("RGBA", (box[2] - box[0] + 4, box[3] - box[1] + 4), (0, 0, 0, 0))
    ImageDraw.Draw(t).text((2 - box[0], 2 - box[1]), s, font=f, fill=color)
    t = t.rotate(turn, expand=True)
    layer.paste(t, (int(at[0] - t.width / 2), int(at[1] - t.height / 2)), t)


# Piste : 400 x 40 m, 10 px par mètre. x vers l'est ; haut de l'image = nord.
P = 10
W, H = 400 * P, 40 * P
runway = ground(W, H, (62, 63, 66), 1)
marks = Image.new("L", (W, H), 0)
d = ImageDraw.Draw(marks)
for _ in range(90):  # traces de pneus aux deux touchers
    x = rng.normal(55, 22) if rng.random() < 0.5 else rng.normal(345, 22)
    z = 20 + rng.normal(0, 3.2)
    n = rng.uniform(8, 30)
    d.line([(x * P, z * P), ((x + n) * P, (z + rng.normal(0, 0.3)) * P)], fill=int(rng.uniform(25, 70)), width=3)
runway.paste((24, 24, 26), (0, 0), marks.filter(ImageFilter.GaussianBlur(2)))


def lines(d, layer):
    for z in (0.8, 38.6):
        d.rectangle([0, z * P, W, (z + 0.6) * P], fill=WHITE)
    for end in (0, 1):
        def bar(a, b, z0, z1):
            x0, x1 = (a, b) if end == 0 else (400 - b, 400 - a)
            d.rectangle([x0 * P, z0 * P, x1 * P, z1 * P], fill=WHITE)
        for i in range(6):  # seuil
            for side in (1, -1):
                c = 20 + side * (2.6 + 2.7 * i)
                bar(4, 24, c - 0.85, c + 0.85)
        for k, a in enumerate((62, 88)):  # zones de toucher
            for i in range(2 - k):
                for side in (1, -1):
                    c = 20 + side * (6 + 2.6 * i)
                    bar(a, a + 14, c - 0.8, c + 0.8)
        bar(100, 128, 12.2, 14.6)
        bar(100, 128, 25.4, 27.8)
    x = 56
    while x < 344:  # axe
        d.rectangle([x * P, 19.7 * P, (x + 14) * P, 20.3 * P], fill=WHITE)
        x += 24
    # Le pilote qui arrive par l'ouest lit 09, celui qui arrive par l'est lit 27.
    text(layer, (38 * P, 20 * P), "09", 13 * P, -90)
    text(layer, (362 * P, 20 * P), "27", 13 * P, 90)


paint(runway, lines).save(f"{OUT}/piste.png")

# Aire de départ et parking : 200 x 34 m, 12 px par mètre.
P = 12
W, H = 200 * P, 34 * P
apron = ground(W, H, (112, 111, 106), 1, 5)
d = ImageDraw.Draw(apron)
for x in range(0, W, 5 * P):
    d.line([(x, 0), (x, H)], fill=(84, 83, 80), width=2)
for z in range(0, H, 5 * P):
    d.line([(0, z), (W, z)], fill=(84, 83, 80), width=2)


def apron_marks(d, layer):
    def line(a, b, color=YELLOW, w=0.25):
        d.line([(a[0] * P, a[1] * P), (b[0] * P, b[1] * P)], fill=color, width=int(w * P))
    line((4, 24.5), (196, 24.5))
    for x, label in ((40, "1"), (40, "2"), (40, "3")):
        pass
    for x in (124, 146):  # aires d'hélicoptère
        c = (x * P, 10 * P)
        for r, color, w in ((8.2, YELLOW, 0.45), (6.2, WHITE, 0.3)):
            d.ellipse([c[0] - r * P, c[1] - r * P, c[0] + r * P, c[1] + r * P], outline=color, width=int(w * P))
        text(layer, c, "H", 6 * P, 0)
    for x in range(88, 112, 2):  # passage piéton face à l'entrée
        d.rectangle([x * P + 4, 1 * P, (x + 1) * P + 4, 6 * P], fill=WHITE)
    line((100, 7), (100, 14), WHITE)
    text(layer, (91.5 * P, 10.5 * P), "< AVIONS", int(1.9 * P), 0)
    text(layer, (107.5 * P, 10.5 * P), "HÉLICO >", int(1.9 * P), 0)


paint(apron, apron_marks, 0.12).save(f"{OUT}/aire.png")

# Cible d'atterrissage : 16 m, 40 px par mètre.
P = 40
S = 16 * P
target = ground(S, S, (92, 92, 90), 1, 5)


def rings(d, layer):
    c = S / 2
    for r, color in ((7.6, WHITE), (6.9, RED), (5.0, WHITE), (4.7, BLUE), (3.0, WHITE), (2.7, RED), (1.5, YELLOW)):
        d.ellipse([c - r * P, c - r * P, c + r * P, c + r * P], fill=color)
    text(layer, (c, c), "H", int(1.9 * P), 0, (20, 20, 22, 255))


paint(target, rings, 0.08).save(f"{OUT}/cible.png")

# Campagne de l'essai : 4 km de champs, 2 m par pixel (retirée à l'assemblage).
N = 2048
seeds = rng.uniform(0, N, (420, 2)).astype('float32')
ang = rng.uniform(0, math.pi, 420)
tones = np.array([(74, 92, 40), (92, 108, 46), (120, 118, 58), (62, 82, 38), (134, 122, 70), (84, 98, 52), (104, 92, 58)])[rng.integers(0, 7, 420)]
small = 512
yy, xx = np.mgrid[0:small, 0:small] * (N / small)
wob = np.asarray(Image.fromarray(rng.normal(0, 30, (18, 18)).astype("float32")).resize((small, small), Image.BICUBIC))
d = np.stack([np.abs(xx + wob - x) + np.abs(yy - wob - y) for x, y in seeds])
near = d.argmin(0)
part = np.partition(d, 1, axis=0)
hedge = Image.fromarray(((part[1] - part[0]) < 7).astype("uint8") * 255).resize((N, N), Image.BILINEAR)
idx = np.asarray(Image.fromarray(near.astype("int32")).resize((N, N), Image.NEAREST))
yy, xx = np.mgrid[0:N, 0:N]
rows = np.sin((xx * np.cos(ang[idx]) + yy * np.sin(ang[idx])) * 1.6) * 5
img = tones[idx] + rows[..., None]
h = np.asarray(hedge)[..., None] / 255
img = img * (1 - h) + np.array((38, 54, 26)) * h
g = np.hypot(np.maximum(np.abs(xx - N / 2) - 125, 0), np.maximum(np.abs(yy - N / 2 - 10) - 75, 0))[..., None]
k = np.clip(1 - g / 12, 0, 1)
img = img * (1 - k) + (np.array((84, 100, 46))) * k
Image.fromarray(np.clip(img * 0.82, 0, 255).astype("uint8")).save(f"{OUT}/campagne.png")
